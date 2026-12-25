//! Conversion with the real libmpv and `ffmpeg` (skipped when one of them is missing).

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use lanterna_core::cast::Container;
use lanterna_core::convert::{
    Batch, Capabilities, Choice, Choices, Destination, Event, Failure, Format, Kind, Limits, Loss,
    Notice, Phase, Quality, Reader, Refusal, Saved, Session, Start, Summary, Tools,
};
use lanterna_core::engine::mpv::MpvLib;
use lanterna_core::speech::events::EventQueue;

mod common;

use common::paths::ffmpeg;

const LONGEST: Duration = Duration::from_secs(120);

/// Runs `body` with the real tools.
fn with_tools(body: impl FnOnce(PathBuf, Arc<MpvLib>) + Send + 'static) {
    let Some(ffmpeg) = ffmpeg() else { return };
    common::mpv::run_mpv(600, |dll| body(ffmpeg, MpvLib::load(&dll).unwrap()));
}

/// A 48 kHz 16-bit stereo WAV file of `seconds` of noise: the bundled `ffmpeg` has no source of
/// its own.
fn noise(path: &Path, seconds: u32) {
    let data = seconds * 192_000;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + data).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    for field in [16, 0x0002_0001, 48_000, 192_000, 0x0010_0004_u32] {
        wav.extend(field.to_le_bytes());
    }
    wav.extend(b"data");
    wav.extend(data.to_le_bytes());
    let mut state = 1u32;
    for _ in 0..data / 2 {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        wav.extend(((state >> 18) as i16).to_le_bytes());
    }
    fs::write(path, wav).unwrap();
}

/// Writes `output` from the sound of `input`.
fn encode(ffmpeg: &Path, input: &Path, codec: &str, title: &str, output: &Path) {
    let mut out = OsString::from("file:");
    out.push(output);
    let status = Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-y", "-i"])
        .arg(input)
        .args([
            "-c:a",
            codec,
            "-metadata",
            &format!("title={title}"),
            "-metadata",
        ])
        .arg("artist=The Lanterns")
        .arg(out)
        .status()
        .unwrap();
    assert!(status.success());
}

/// How the samples of a WAV source are written.
#[derive(Clone, Copy, PartialEq)]
enum Samples {
    Int,
    Float,
}

/// A WAV file of two seconds of noise. With a `mask` of speakers it says where each channel goes.
fn wave(path: &Path, rate: u32, channels: u16, bits: u16, kind: Samples, mask: Option<u32>) {
    let block = channels * bits / 8;
    let plain: u16 = if kind == Samples::Float { 3 } else { 1 };
    let mut format = Vec::new();
    format.extend(if mask.is_some() { 0xFFFE_u16 } else { plain }.to_le_bytes());
    format.extend(channels.to_le_bytes());
    format.extend(rate.to_le_bytes());
    format.extend((rate * u32::from(block)).to_le_bytes());
    format.extend(block.to_le_bytes());
    format.extend(bits.to_le_bytes());
    if let Some(mask) = mask {
        format.extend(22u16.to_le_bytes());
        format.extend(bits.to_le_bytes());
        format.extend(mask.to_le_bytes());
        // The GUID of the samples.
        format.extend(plain.to_le_bytes());
        format.extend([0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113]);
    }
    let data = 2 * rate * u32::from(block);
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((20 + format.len() as u32 + data).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend((format.len() as u32).to_le_bytes());
    wav.extend(format);
    wav.extend(b"data");
    wav.extend(data.to_le_bytes());
    let mut state = 1u32;
    for _ in 0..data / u32::from(bits / 8) {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        // The high bits of the state are the random ones.
        let noise = state.cast_signed() >> 4;
        let sample = match kind {
            Samples::Int => noise.to_le_bytes(),
            Samples::Float => (noise as f32 / 2_147_483_648.0).to_le_bytes(),
        };
        wav.extend(&sample[4 - usize::from(bits / 8)..]);
    }
    fs::write(path, wav).unwrap();
}

/// Runs `ffmpeg` on `input` with `args` between it and `output`.
fn run(ffmpeg: &Path, input: &Path, args: &[&str], output: &Path) {
    let status = Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-y", "-i"])
        .arg(input)
        .args(args)
        .arg(output)
        .status()
        .unwrap();
    assert!(status.success(), "{args:?} {input:?}");
}

/// The decoded samples of the sound of `path`, as 24-bit PCM. `scratch` is written over.
fn samples(ffmpeg: &Path, path: &Path, scratch: &Path) -> Vec<u8> {
    let args = [
        "-map",
        "0:a:0",
        "-map_metadata",
        "-1",
        "-c:a",
        "pcm_s24le",
        "-f",
        "wav",
    ];
    run(ffmpeg, path, &args, scratch);
    let wav = fs::read(scratch).unwrap();
    let data = wav.windows(4).position(|w| w == b"data").unwrap();
    wav[data + 8..].to_vec()
}

/// The sound formats this `ffmpeg` can write. An old one of the system may lack some.
fn offered(ffmpeg: &Path) -> Vec<Format> {
    let offered = Capabilities::probe(ffmpeg).formats(Kind::Audio);
    for &format in Format::all_for(Kind::Audio) {
        if !offered.contains(&format) {
            // The bundled one writes them all.
            common::mpv::missing_tool(&format!("this ffmpeg cannot write {format:?}"));
        }
    }
    offered
}

/// Converts `files` to WAV in `dest`, and the highest share seen before the end.
fn convert(
    ffmpeg: &Path,
    lib: &Arc<MpvLib>,
    cache: &Path,
    files: &[PathBuf],
    dest: Destination,
) -> (Summary, f32) {
    let high = Choice {
        format: Format::Wav,
        quality: Quality::High,
    };
    convert_to(high, ffmpeg, lib, cache, files, dest)
}

fn convert_to(
    audio: Choice,
    ffmpeg: &Path,
    lib: &Arc<MpvLib>,
    cache: &Path,
    files: &[PathBuf],
    dest: Destination,
) -> (Summary, f32) {
    let events = EventQueue::new();
    let (wake, woken) = channel();
    events.set_waker(move || {
        let _ = wake.send(());
    });
    let choices = Choices {
        audio,
        ..Choices::default()
    };
    let tools = Arc::new(Tools {
        ffmpeg: Some(ffmpeg.to_path_buf()),
        mpv: Some(Arc::clone(lib)),
        cache_dir: cache.to_path_buf(),
    });
    let files = files.iter().map(|f| (f.clone(), Kind::Audio)).collect();
    let batch = Batch::start(files, choices, dest, tools, Arc::clone(&events));
    let deadline = Instant::now() + LONGEST;
    let mut share = 0.0;
    loop {
        for event in events.take() {
            if let Event::Finished(summary) = event {
                assert_eq!(batch.progress().share, 1.0);
                return (summary, share);
            }
        }
        let now = batch.progress().share;
        // 1 is what an ended batch says, which this one may be by now.
        if now < 1.0 {
            assert!(now >= share, "{now} after {share}");
            share = now;
        }
        assert!(Instant::now() < deadline, "the batch does not end");
        let _ = woken.recv_timeout(Duration::from_millis(5));
    }
}

/// The seconds of sound of the WAV file `path`, as the reader sees it.
fn seconds(reader: &mut Reader, path: &Path) -> f64 {
    let facts = reader.media(path, &AtomicBool::new(false)).unwrap();
    assert_eq!(facts.media.container, Container::Wav);
    assert_eq!(facts.media.audio.len(), 1);
    facts.media.duration.unwrap()
}

fn files_in(dir: &Path) -> usize {
    fs::read_dir(dir).unwrap().count()
}

#[test]
fn every_ffmpeg_can_write_wav() {
    let Some(ffmpeg) = ffmpeg() else { return };
    assert!(offered(&ffmpeg).contains(&Format::Wav));
}

/// What each format makes of a source: its channels and its rate.
fn expected(format: Format, channels: u8, rate: u32) -> (u8, u32) {
    match format {
        Format::Mp3 => (channels.min(2), rate.min(48_000)),
        Format::M4a => (channels, rate.min(96_000)),
        Format::Opus => (channels, 48_000),
        _ => (channels, rate),
    }
}

#[test]
fn every_format_from_every_kind_of_sound() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let formats = offered(&ffmpeg);
        // Rate, channels, bits, samples and, for 5.1 with its speakers at the sides as films
        // have it, the mask.
        let sounds = [
            ("song", 44_100, 2, 16, Samples::Int, None),
            ("memo", 8_000, 1, 16, Samples::Int, None),
            ("surround", 48_000, 6, 16, Samples::Int, None),
            ("sides", 48_000, 6, 16, Samples::Int, Some(0x60F)),
            ("studio", 192_000, 2, 24, Samples::Int, None),
            ("wide", 48_000, 2, 32, Samples::Int, None),
            ("float", 48_000, 2, 32, Samples::Float, None),
        ];
        let sources = sounds.map(|(name, rate, channels, bits, kind, mask)| {
            let wav = dir.path().join(format!("{name}.wav"));
            wave(&wav, rate, channels, bits, kind, mask);
            // In a MOV, which is none of the formats, so that all eight have work to do.
            let source = dir.path().join(format!("{name}.mov"));
            run(&ffmpeg, &wav, &["-c:a", "copy"], &source);
            source
        });
        let scratch = dir.path().join("decoded.wav");
        let mut reader = Reader::new(&lib).unwrap();
        for format in formats {
            let out = tempfile::tempdir().unwrap();
            let choice = Choice {
                format,
                quality: Quality::High,
            };
            let dest = Destination::Folder(out.path().to_path_buf());
            let (summary, _) = convert_to(choice, &ffmpeg, &lib, cache.path(), &sources, dest);
            assert_eq!(summary.failed, [], "{format:?}");
            assert_eq!(summary.made.len(), sources.len(), "{format:?}");
            for ((source, made), sound) in sources.iter().zip(&summary.made).zip(sounds) {
                let (name, rate, channels, bits, ..) = sound;
                let what = format!("{name} to {format:?}");
                let facts = reader.media(made, &AtomicBool::new(false)).unwrap();
                let got = facts.media.duration.unwrap();
                assert!((got - 2.0).abs() <= 0.1, "{what}: {got}");
                let (channels, rate) = expected(format, u8::try_from(channels).unwrap(), rate);
                assert_eq!(facts.media.audio[0].channels, channels, "{what}");
                assert_eq!(facts.audio[0].sample_rate, rate, "{what}");
                let lost = summary.lost.contains(&(source.clone(), Loss::Channels));
                assert_eq!(lost, channels < u8::try_from(sound.2).unwrap(), "{what}");
                if format.lossless() {
                    assert_eq!(u16::from(facts.audio[0].depth), bits.min(24), "{what}");
                    let original = samples(&ffmpeg, source, &scratch);
                    assert!(samples(&ffmpeg, made, &scratch) == original, "{what}");
                }
            }
            // What was just made is known to be in its format already.
            let dest = Destination::Folder(out.path().to_path_buf());
            let (again, _) = convert_to(choice, &ffmpeg, &lib, cache.path(), &summary.made, dest);
            assert_eq!(
                again.skipped,
                sources.len(),
                "{format:?}: {:?}",
                again.failed
            );
        }
    });
}

/// The speakers of a WAV mask, lowest bit first: front left and right, centre, low frequencies,
/// back left and right, front left and right of centre, back centre, side left and right.
const SPEAKERS: usize = 11;

/// The tone of the channel of one speaker. The one for low frequencies is low enough to pass.
fn tone(speaker: usize) -> f64 {
    match speaker {
        3 => 60.0,
        _ => 500.0 + 350.0 * speaker as f64,
    }
}

fn speakers_of(mask: u32) -> Vec<usize> {
    (0..SPEAKERS).filter(|s| mask & (1 << s) != 0).collect()
}

/// Half a second of 48 kHz 24-bit sound with the tone of each speaker of `mask` in its channel.
/// The low bits are noise, so that a sample changed in any way shows.
fn tones(path: &Path, mask: u32) {
    let speakers = speakers_of(mask);
    let channels = u16::try_from(speakers.len()).unwrap();
    wave(path, 48_000, channels, 24, Samples::Int, Some(mask));
    let mut wav = fs::read(path).unwrap();
    let data = wav.windows(4).position(|w| w == b"data").unwrap() + 8;
    wav.truncate(data);
    let mut state = 1u32;
    for n in 0..24_000 {
        for &speaker in &speakers {
            let turn = std::f64::consts::TAU * tone(speaker) * f64::from(n) / 48_000.0;
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let sample = (turn.sin() * 2_048_000.0) as i32 + (state >> 24) as i32;
            wav.extend(&sample.to_le_bytes()[..3]);
        }
    }
    let (riff, length) = (wav.len() - 8, wav.len() - data);
    wav[4..8].copy_from_slice(&u32::try_from(riff).unwrap().to_le_bytes());
    wav[data - 4..data].copy_from_slice(&u32::try_from(length).unwrap().to_le_bytes());
    fs::write(path, wav).unwrap();
}

/// How strong `frequency` is in 48 kHz `samples`, as an amplitude (Goertzel).
fn strength(samples: &[f64], frequency: f64) -> f64 {
    let factor = 2.0 * (std::f64::consts::TAU * frequency / 48_000.0).cos();
    let (mut a, mut b) = (0.0, 0.0);
    for &sample in samples {
        (a, b) = (sample + factor * a - b, a);
    }
    (a * a + b * b - factor * a * b).max(0.0).sqrt() / samples.len() as f64 * 2.0
}

/// One channel of a file.
struct Channel {
    speaker: usize,
    /// The speakers whose tones it holds.
    tones: Vec<usize>,
    /// In 24 bits.
    samples: Vec<i32>,
}

/// The channels of `path`. A file that names no speakers is taken as a player takes it: the usual
/// ones for its number of channels.
fn heard(ffmpeg: &Path, path: &Path, scratch: &Path) -> Vec<Channel> {
    let args = ["-map", "0:a:0", "-c:a", "pcm_s24le", "-f", "wav"];
    run(ffmpeg, path, &args, scratch);
    let wav = fs::read(scratch).unwrap();
    let chunk = |name: &[u8]| wav.windows(4).position(|w| w == name).unwrap() + 8;
    let format = &wav[chunk(b"fmt ")..];
    let channels = usize::from(u16::from_le_bytes([format[2], format[3]]));
    let mut mask = if format[..2] == [0xFE, 0xFF] {
        u32::from_le_bytes(format[20..24].try_into().unwrap())
    } else {
        0
    };
    if mask == 0 {
        let usual = [0x4, 0x3, 0x0B, 0x107, 0x37, 0x3F, 0x70F, 0x63F];
        mask = usual[channels - 1];
    }
    let speakers = speakers_of(mask);
    assert_eq!(speakers.len(), channels, "{path:?}");
    let samples: Vec<i32> = wav[chunk(b"data")..]
        .as_chunks::<3>()
        .0
        .iter()
        .map(|s| i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8)
        .collect();
    speakers
        .iter()
        .enumerate()
        .map(|(channel, &speaker)| {
            let samples: Vec<i32> = samples[channel..]
                .iter()
                .step_by(channels)
                .copied()
                .collect();
            // A fifth of a second past the start, clear of what an encoder does at the edges.
            let middle: Vec<f64> = samples
                .iter()
                .skip(4_800)
                .take(9_600)
                .map(|&s| f64::from(s) / 256.0)
                .collect();
            let tones = (0..SPEAKERS)
                .filter(|&other| strength(&middle, tone(other)) > 1000.0)
                .collect();
            Channel {
                speaker,
                tones,
                samples,
            }
        })
        .collect()
}

/// Where a tone of `source` belongs in an output of `speakers`: its own speaker, or the one of the
/// other pair when the source has only one of the side and back pairs.
fn belongs(speaker: usize, source: u32, speakers: &[usize]) -> Option<usize> {
    if speakers.contains(&speaker) {
        return Some(speaker);
    }
    let one_pair = source & 0x30 == 0 || source & 0x600 == 0;
    let other = match speaker {
        4 | 5 => speaker + 5,
        9 | 10 => speaker - 5,
        _ => return None,
    };
    (one_pair && speakers.contains(&other)).then_some(other)
}

/// Every channel of every layout stays at its speaker, or the batch says that it could not.
#[test]
fn each_channel_stays_at_its_speaker_or_is_reported() {
    use Format::*;
    let layouts = [
        ("2.1", 0x0B),
        ("3.0", 0x07),
        ("3.1", 0x0F),
        ("4.0", 0x107),
        ("quad", 0x33),
        ("5.0", 0x37),
        ("5.0(side)", 0x607),
        ("5.1", 0x3F),
        ("5.1(side)", 0x60F),
        ("6.0", 0x707),
        ("6.1", 0x70F),
        ("6.1(back)", 0x13F),
        ("hexagonal", 0x137),
        ("7.0", 0x637),
        ("7.1", 0x63F),
        ("7.1(wide)", 0xFF),
        ("7.1(wide-side)", 0x6CF),
        ("octagonal", 0x737),
    ];
    // What a format cannot hold without mixing it.
    let folded = |format: Format, layout: &str| match format {
        Mp3 => true,
        Alac => ["7.0", "7.1", "octagonal"].contains(&layout),
        Opus | Ogg => ["7.1(wide)", "7.1(wide-side)", "octagonal"].contains(&layout),
        _ => false,
    };
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let sources = layouts.map(|(name, mask)| {
            let wav = dir.path().join(format!("{name}.wav"));
            tones(&wav, mask);
            let source = dir.path().join(format!("{name}.mov"));
            run(&ffmpeg, &wav, &["-c:a", "copy"], &source);
            source
        });
        let scratch = dir.path().join("decoded.wav");
        let mut wrong = Vec::new();
        for format in offered(&ffmpeg) {
            let out = tempfile::tempdir().unwrap();
            let choice = Choice {
                format,
                quality: Quality::High,
            };
            let dest = Destination::Folder(out.path().to_path_buf());
            let (summary, _) = convert_to(choice, &ffmpeg, &lib, cache.path(), &sources, dest);
            assert_eq!(summary.failed, [], "{format:?}");
            for ((source, made), (name, mask)) in sources.iter().zip(&summary.made).zip(layouts) {
                let what = format!("{name} to {format:?}");
                let lost = summary.lost.contains(&(source.clone(), Loss::Channels));
                if lost != folded(format, name) {
                    wrong.push(format!("{what}: reported lost: {lost}"));
                }
                if lost {
                    continue;
                }
                let original = heard(&ffmpeg, source, &scratch);
                let got = heard(&ffmpeg, made, &scratch);
                let speakers: Vec<usize> = got.iter().map(|c| c.speaker).collect();
                let mut expected = vec![Vec::new(); got.len()];
                let mut right = true;
                for channel in &original {
                    let Some(place) = belongs(channel.speaker, mask, &speakers) else {
                        right = false;
                        continue;
                    };
                    let at = speakers.iter().position(|&s| s == place).unwrap();
                    expected[at].push(channel.speaker);
                    if format.lossless() && got[at].samples != channel.samples {
                        wrong.push(format!("{what}: speaker {place} changed"));
                    }
                }
                let got: Vec<_> = got.into_iter().map(|c| c.tones).collect();
                if !right || got != expected {
                    wrong.push(format!("{what}: {speakers:?} hold {got:?}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}

/// A WAV without a mask names no speakers: `ffmpeg` assumes the usual ones for the number of
/// channels, and ten are more than any format but WAV takes as they are.
#[test]
fn a_sound_that_names_no_speakers_is_converted() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let sources = [3, 10].map(|channels| {
            let wav = dir.path().join(format!("{channels}.wav"));
            wave(&wav, 48_000, channels, 16, Samples::Int, None);
            let source = dir.path().join(format!("{channels}.mov"));
            run(&ffmpeg, &wav, &["-c:a", "copy"], &source);
            source
        });
        let mut reader = Reader::new(&lib).unwrap();
        for format in offered(&ffmpeg) {
            let out = tempfile::tempdir().unwrap();
            let choice = Choice {
                format,
                quality: Quality::High,
            };
            let dest = Destination::Folder(out.path().to_path_buf());
            let (summary, _) = convert_to(choice, &ffmpeg, &lib, cache.path(), &sources, dest);
            assert_eq!(summary.failed, [], "{format:?}");
            for (made, channels) in summary.made.iter().zip([3u8, 10]) {
                let facts = reader.media(made, &AtomicBool::new(false)).unwrap();
                let expected = match format {
                    Format::Mp3 => 2,
                    Format::Wav => channels,
                    // 2.1 has no layout of its own there: silent channels make it 5.1.
                    Format::Opus | Format::Ogg | Format::Alac => 6,
                    _ if channels > 8 => 6,
                    _ => channels,
                };
                let got = facts.media.audio[0].channels;
                assert_eq!(got, expected, "{channels} channels to {format:?}");
                // Only those mixed into fewer channels are told of.
                let told = summary
                    .lost
                    .iter()
                    .filter(|l| l.1 == Loss::Channels)
                    .count();
                let mixed = [3, 10].into_iter().filter(|&from| match format {
                    Format::Mp3 => true,
                    Format::Wav => false,
                    _ => from == 10,
                });
                assert_eq!(told, mixed.count(), "{format:?}");
            }
        }
    });
}

/// Sound that already fits keeps its packets, so it decodes to the very same samples.
#[test]
fn a_sound_that_fits_is_copied() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let scratch = dir.path().join("decoded.wav");
        let fixtures = common::paths::repo_root().join("core/tests/fixtures/convert");
        let wav = dir.path().join("noise.wav");
        noise(&wav, 2);
        let pcm = dir.path().join("pcm.mov");
        run(&ffmpeg, &wav, &["-c:a", "copy"], &pcm);
        // Raw AAC has to be given the header of an MP4.
        let formats = offered(&ffmpeg);
        let mut cases = vec![
            (Format::M4a, fixtures.join("loudfirst.aac")),
            (Format::Wav, pcm),
        ];
        cases.retain(|(format, _)| formats.contains(format));
        for (format, encoder) in [
            (Format::Opus, "libopus"),
            (Format::Ogg, "libvorbis"),
            (Format::Mp3, "libmp3lame"),
            (Format::Flac, "flac"),
        ] {
            if !formats.contains(&format) {
                continue;
            }
            let source = dir.path().join(format!("{encoder}.mov"));
            // MOV does not take every one of them; MP4 does.
            let source = match format {
                Format::Mp3 => source,
                _ => source.with_extension("mp4"),
            };
            run(&ffmpeg, &wav, &["-c:a", encoder], &source);
            cases.push((format, source));
        }
        for (format, source) in cases {
            let out = tempfile::tempdir().unwrap();
            let choice = Choice {
                format,
                quality: Quality::High,
            };
            let dest = Destination::Folder(out.path().to_path_buf());
            let files = [source.clone()];
            let (summary, _) = convert_to(choice, &ffmpeg, &lib, cache.path(), &files, dest);
            assert_eq!(summary.failed, [], "{format:?}");
            let original = samples(&ffmpeg, &source, &scratch);
            let made = samples(&ffmpeg, &summary.made[0], &scratch);
            // A container may say less than another about where the last packet of an encoder
            // ends, which leaves a few milliseconds of padding.
            let shared = original.len().min(made.len());
            assert!(
                original.len().abs_diff(made.len()) < original.len() / 100,
                "{format:?}: {} and {} bytes",
                original.len(),
                made.len()
            );
            assert!(
                made[..shared] == original[..shared],
                "{format:?} was not copied"
            );
        }
    });
}

#[test]
fn an_m4b_keeps_its_chapters() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let fixtures = common::paths::repo_root().join("core/tests/fixtures/convert");
        let book = dir.path().join("book.m4b");
        fs::copy(fixtures.join("chapters.m4a"), &book).unwrap();
        let mut reader = Reader::new(&lib).unwrap();
        let cancel = AtomicBool::new(false);
        let chapters = reader.media(&book, &cancel).unwrap().chapters.len();
        assert!(chapters > 1, "{chapters}");
        for format in offered(&ffmpeg) {
            let out = tempfile::tempdir().unwrap();
            // Medium: at High it is M4A already.
            let choice = Choice {
                format,
                quality: Quality::Medium,
            };
            let dest = Destination::Folder(out.path().to_path_buf());
            let files = [book.clone()];
            let (summary, _) = convert_to(choice, &ffmpeg, &lib, cache.path(), &files, dest);
            assert_eq!(summary.failed, [], "{format:?}");
            let kept = reader
                .media(&summary.made[0], &cancel)
                .unwrap()
                .chapters
                .len();
            let lost = summary.lost.contains(&(book.clone(), Loss::Chapters));
            let has_them = !matches!(format, Format::Flac | Format::Wav);
            assert_eq!(kept, if has_them { chapters } else { 0 }, "{format:?}");
            assert_eq!(lost, !has_them, "{format:?}");
        }
    });
}

/// The metadata file of chapters that start at `starts`, in milliseconds.
fn chapter_list(starts: &[u32]) -> String {
    let mut text = String::from(";FFMETADATA1\ntitle=The Film\n");
    for (i, start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(start + 1000);
        text.push_str(&format!(
            "[CHAPTER]\nTIMEBASE=1/1000\nSTART={start}\nEND={end}\ntitle=Part {i}\n"
        ));
    }
    text
}

#[test]
fn chapter_times_and_the_language_of_the_track_are_kept() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let wav = dir.path().join("noise.wav");
        noise(&wav, 70);
        let list = dir.path().join("list.txt");
        let starts = [0, 500, 1499, 2500, 61_700];
        fs::write(&list, chapter_list(&starts)).unwrap();
        let book = dir.path().join("book.m4b");
        let made = Command::new(&ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&wav)
            .args(["-f", "ffmetadata", "-i"])
            .arg(&list)
            .args(["-map", "0:a", "-map_metadata", "1", "-map_chapters", "1"])
            .args(["-metadata:s:a", "language=ita", "-c:a", "aac", "-f", "ipod"])
            .arg(&book)
            .status()
            .unwrap();
        assert!(made.success());
        let cancel = AtomicBool::new(false);
        let mut reader = Reader::new(&lib).unwrap();
        for format in offered(&ffmpeg) {
            let out = tempfile::tempdir().unwrap();
            let choice = Choice {
                format,
                quality: Quality::Medium,
            };
            let dest = Destination::Folder(out.path().to_path_buf());
            let files = [book.clone()];
            let (summary, _) = convert_to(choice, &ffmpeg, &lib, cache.path(), &files, dest);
            assert_eq!(summary.failed, [], "{format:?}");
            let facts = reader.media(&summary.made[0], &cancel).unwrap();
            // A player takes it from the track; FLAC, MP3 and AIFF have it for the whole file.
            if matches!(
                format,
                Format::M4a | Format::Alac | Format::Opus | Format::Ogg
            ) {
                let language = facts.audio[0].language.as_deref();
                assert_eq!(language, Some("ita"), "{format:?}");
            }
            // ID3 has a frame for it, which this `ffmpeg` writes and does not read back.
            let written = fs::read(&summary.made[0]).unwrap();
            let holds = |text: &[u8]| written.windows(text.len()).any(|part| part == text);
            match format {
                Format::Mp3 | Format::Aiff => assert!(holds(b"TLAN") && holds(b"ita")),
                Format::Flac => assert!(holds(b"language=ita")),
                _ => {}
            }
            if !matches!(format, Format::Flac | Format::Wav) {
                // The delay of an encoder moves them by a few hundredths of a second.
                let near =
                    facts.chapters.len() == starts.len()
                        && facts.chapters.iter().zip(starts).all(|(chapter, ms)| {
                            (chapter.start - f64::from(ms) / 1000.0).abs() < 0.05
                        });
                assert!(near, "{format:?}: {:?}", facts.chapters);
                let titles = facts.chapters.iter().filter_map(|c| c.title.as_deref());
                assert!(
                    titles.eq(["Part 0", "Part 1", "Part 2", "Part 3", "Part 4"]),
                    "{format:?}: {:?}",
                    facts.chapters
                );
                assert!(!summary.lost.iter().any(|l| l.1 == Loss::Chapters));
            }
            assert!(
                facts
                    .tags
                    .iter()
                    .any(|(n, v)| n.eq_ignore_ascii_case("title") && v == "The Film"),
                "{format:?}: {:?}",
                facts.tags
            );
        }
    });
}

/// The tones of the tracks of [`film`], by speaker.
const TRACKS: [usize; 3] = [0, 4, 9];

/// A video of a few frames at `path`, with one AAC track for each of `tracks`, which holds the tone
/// of that speaker. `default` is the track marked as such, when one is. `more` goes before the
/// output.
fn film(ffmpeg: &Path, path: &Path, tracks: &[usize], default: Option<usize>, more: &[&str]) {
    let scratch = tempfile::tempdir().unwrap();
    let frame = scratch.path().join("frame.png");
    png_of(&frame, 64, 48);
    let frames = scratch.path().join("frames");
    fs::write(&frames, fs::read(&frame).unwrap().repeat(5)).unwrap();
    let mut command = Command::new(ffmpeg);
    command
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "image2pipe",
            "-framerate",
            "10",
            "-i",
        ])
        .arg(&frames);
    for (i, &speaker) in tracks.iter().enumerate() {
        let wav = scratch.path().join(format!("{i}.wav"));
        tones(&wav, 1 << speaker);
        // Named mono, as AAC takes no layout of one speaker off the middle.
        let mut bytes = fs::read(&wav).unwrap();
        bytes[40..44].copy_from_slice(&4u32.to_le_bytes());
        fs::write(&wav, bytes).unwrap();
        command.arg("-i").arg(wav);
    }
    command.args(["-map", "0:v"]);
    for i in 0..tracks.len() {
        command.args(["-map", &format!("{}:a", i + 1)]);
    }
    command.args(["-c:v", "copy", "-c:a", "aac"]);
    for i in 0..tracks.len() {
        let mark = if default == Some(i) { "default" } else { "0" };
        command.args([format!("-disposition:a:{i}"), mark.into()]);
    }
    let made = command.args(more).arg(path).status().unwrap();
    assert!(made.success(), "{path:?}");
}

/// The tones heard in the one channel of `path`.
fn tone_of(ffmpeg: &Path, path: &Path) -> Vec<usize> {
    let scratch = tempfile::tempdir().unwrap();
    let channels = heard(ffmpeg, path, &scratch.path().join("heard.wav"));
    channels[0].tones.clone()
}

/// A session with the real tools, and what wakes the application.
struct Panel {
    session: Session,
    woken: Receiver<()>,
    /// The longest a wait lasts.
    longest: Duration,
    _cache: tempfile::TempDir,
}

impl Panel {
    fn new(ffmpeg: &Path, lib: &Arc<MpvLib>) -> Panel {
        let cache = tempfile::tempdir().unwrap();
        let tools = Tools {
            ffmpeg: Some(ffmpeg.to_path_buf()),
            mpv: Some(Arc::clone(lib)),
            cache_dir: cache.path().to_path_buf(),
        };
        let session = Session::new(tools, Saved::default());
        let (wake, woken) = channel();
        session.set_waker(move || {
            let _ = wake.send(());
        });
        let mut panel = Panel {
            session,
            woken,
            longest: LONGEST,
            _cache: cache,
        };
        panel.until(|session| session.view().ready);
        panel
    }

    fn until(&mut self, wanted: impl Fn(&Session) -> bool) {
        let deadline = Instant::now() + self.longest;
        loop {
            self.session.poll();
            if wanted(&self.session) {
                return;
            }
            assert!(Instant::now() < deadline, "{:?}", self.session.view());
            let _ = self.woken.recv_timeout(Duration::from_millis(20));
        }
    }

    fn convert(&mut self) -> Summary {
        // The folders of what was added are asked about on a thread of their own.
        self.until(|session| session.view().can_start);
        assert_eq!(self.session.start(), Start::Checking);
        self.until(|session| matches!(session.view().phase, Phase::Done(_)));
        match self.session.view().phase {
            Phase::Done(summary) => summary,
            _ => unreachable!(),
        }
    }
}

#[test]
fn the_track_being_heard_is_taken() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("film.mkv");
        film(&ffmpeg, &file, &TRACKS, Some(1), &[]);
        let mut panel = Panel::new(&ffmpeg, &lib);
        panel.session.add(std::slice::from_ref(&file));
        panel.session.choose(Kind::Video, Format::Wav);
        // The person changes the track after the file was added: what counts is what is heard at
        // the start. The first stream is the picture.
        panel
            .session
            .set_open_file(Some((vec![file.clone()], Some(1))));
        panel
            .session
            .set_open_file(Some((vec![file.clone()], Some(3))));
        let summary = panel.convert();
        assert_eq!(summary.failed, []);
        assert_eq!(tone_of(&ffmpeg, &summary.made[0]), [TRACKS[2]]);
    });
}

#[test]
fn a_film_whose_second_track_is_heard_becomes_an_m4a_of_it() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("film.mkv");
        film(&ffmpeg, &file, &TRACKS, Some(0), &[]);
        let mut panel = Panel::new(&ffmpeg, &lib);
        panel.session.add(std::slice::from_ref(&file));
        panel.session.choose(Kind::Video, Format::M4a);
        panel
            .session
            .set_open_file(Some((vec![file.clone()], Some(2))));
        let summary = panel.convert();
        assert_eq!(summary.failed, []);
        assert_eq!(tone_of(&ffmpeg, &summary.made[0]), [TRACKS[1]]);
    });
}

#[test]
fn a_later_part_of_the_open_recording_takes_the_track_heard() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let parts = ["one.mkv", "two.mkv"].map(|name| dir.path().join(name));
        for part in &parts {
            film(&ffmpeg, part, &TRACKS, Some(1), &[]);
        }
        let mut panel = Panel::new(&ffmpeg, &lib);
        panel.session.add(&parts[1..]);
        panel.session.choose(Kind::Video, Format::Wav);
        // The recording is open from its first part, which is not in the list.
        panel.session.set_open_file(Some((parts.to_vec(), Some(3))));
        let summary = panel.convert();
        assert_eq!(summary.failed, []);
        assert_eq!(tone_of(&ffmpeg, &summary.made[0]), [TRACKS[2]]);
    });
}

#[test]
fn the_default_track_is_taken_for_other_files() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let files = ["marked.mkv", "unmarked.mkv", "open.mkv"].map(|name| dir.path().join(name));
        film(&ffmpeg, &files[0], &TRACKS, Some(1), &[]);
        film(&ffmpeg, &files[1], &TRACKS, None, &[]);
        film(&ffmpeg, &files[2], &TRACKS, Some(1), &[]);
        let mut panel = Panel::new(&ffmpeg, &lib);
        panel.session.add(&files);
        panel.session.choose(Kind::Video, Format::Wav);
        // A stream the file does not have, as of a track that comes from another file.
        panel
            .session
            .set_open_file(Some((files[2..].to_vec(), Some(9))));
        let summary = panel.convert();
        assert_eq!(summary.failed, []);
        let tones: Vec<_> = summary.made.iter().map(|m| tone_of(&ffmpeg, m)).collect();
        assert_eq!(tones, [[TRACKS[1]], [TRACKS[0]], [TRACKS[1]]]);
    });
}

#[test]
fn a_silent_video_is_refused() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("silent.mkv");
        film(&ffmpeg, &file, &[], None, &[]);
        let mut panel = Panel::new(&ffmpeg, &lib);
        panel.session.add(std::slice::from_ref(&file));
        let summary = panel.convert();
        assert_eq!(summary.failed, [(file, Failure::Refused(Refusal::NoSound))]);
        assert_eq!(files_in(dir.path()), 1);
    });
}

#[test]
fn video_and_song_with_one_name_get_two_names() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let [a, b, out] = ["a", "b", "out"].map(|name| dir.path().join(name));
        for folder in [&a, &b, &out] {
            fs::create_dir(folder).unwrap();
        }
        let files = [a.join("film.mkv"), b.join("film.mp4"), a.join("film.mp3")];
        film(&ffmpeg, &files[0], &TRACKS[..1], None, &[]);
        film(&ffmpeg, &files[1], &TRACKS[..1], None, &[]);
        run(
            &ffmpeg,
            &files[0],
            &["-map", "0:a", "-c:a", "libmp3lame"],
            &files[2],
        );
        let mut panel = Panel::new(&ffmpeg, &lib);
        panel.session.add(&files);
        panel.session.choose(Kind::Video, Format::Mp3);
        panel.session.choose(Kind::Audio, Format::Mp3);
        // Or the song is in the format already.
        panel.session.set_quality(Kind::Audio, Quality::Medium);
        panel
            .session
            .set_destination(Destination::Folder(out.clone()));
        let summary = panel.convert();
        assert_eq!(summary.failed, []);
        let names = ["film.mp3", "film (2).mp3", "film (3).mp3"].map(|n| out.join(n));
        assert_eq!(summary.made, names);
    });
}

/// A video with a title, chapters, a cover and a track that has a title of its own.
fn dressed_film(ffmpeg: &Path, dir: &Path, name: &str) -> PathBuf {
    let list = dir.join("list.txt");
    fs::write(&list, chapter_list(&[0, 100, 200])).unwrap();
    let cover = jpeg(ffmpeg, dir);
    let plain = dir.join("plain.mkv");
    film(ffmpeg, &plain, &TRACKS[..2], None, &[]);
    let path = dir.join(name);
    let mut command = Command::new(ffmpeg);
    command
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(&plain)
        .args(["-f", "ffmetadata", "-i"])
        .arg(&list);
    let mkv = name.ends_with(".mkv");
    if !mkv {
        command.arg("-i").arg(&cover);
    }
    command.args(["-map", "0"]);
    if !mkv {
        command.args(["-map", "2", "-disposition:v:1", "attached_pic"]);
    }
    command.args(["-map_metadata", "1", "-map_chapters", "1", "-c", "copy"]);
    command.args([
        "-metadata:s:a:0",
        "title=Surround",
        "-metadata:s:a:0",
        "language=ita",
    ]);
    if mkv {
        command.arg("-attach").arg(&cover);
        command.args(["-metadata:s:t", "mimetype=image/jpeg"]);
    }
    assert!(command.arg(&path).status().unwrap().success(), "{name}");
    path
}

#[test]
fn a_video_keeps_its_title_chapters_and_cover() {
    with_tools(|ffmpeg, lib| {
        let mut reader = Reader::new(&lib).unwrap();
        let cancel = AtomicBool::new(false);
        for name in ["film.mkv", "film.mp4"] {
            let dir = tempfile::tempdir().unwrap();
            let file = dressed_film(&ffmpeg, dir.path(), name);
            for format in offered(&ffmpeg) {
                let out = tempfile::tempdir().unwrap();
                let mut panel = Panel::new(&ffmpeg, &lib);
                panel.session.add(std::slice::from_ref(&file));
                panel.session.choose(Kind::Video, format);
                panel
                    .session
                    .set_destination(Destination::Folder(out.path().into()));
                let summary = panel.convert();
                let what = format!("{name} to {format:?}");
                assert_eq!(summary.failed, [], "{what}");
                let lost: &[Loss] = match format {
                    Format::Wav => &[Loss::Cover, Loss::Chapters],
                    Format::Flac => &[Loss::Chapters],
                    _ => &[],
                };
                assert_eq!(self::lost(&summary), lost, "{what}");
                let facts = reader.media(&summary.made[0], &cancel).unwrap();
                let title = facts
                    .tags
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case("title"));
                assert_eq!(title.map(|t| t.1.as_str()), Some("The Film"), "{what}");
                assert_eq!(facts.cover.is_some(), format != Format::Wav, "{what}");
                let chapters = if matches!(format, Format::Wav | Format::Flac) {
                    0
                } else {
                    3
                };
                assert_eq!(facts.chapters.len(), chapters, "{what}");
            }
        }
    });
}

/// The AAC of an MP4 made from a Matroska file begins with a handful of samples, which the FLAC
/// encoder takes for the size of its blocks.
#[test]
fn a_track_that_begins_with_a_few_samples_is_converted() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.mkv");
        // At this rate the milliseconds of Matroska leave 10 samples of the encoder's delay.
        film(&ffmpeg, &source, &TRACKS[..1], None, &["-ar", "44100"]);
        let file = dir.path().join("film.mp4");
        run(&ffmpeg, &source, &["-map", "0", "-c", "copy"], &file);
        for format in offered(&ffmpeg) {
            let out = tempfile::tempdir().unwrap();
            let mut panel = Panel::new(&ffmpeg, &lib);
            panel.session.add(std::slice::from_ref(&file));
            panel.session.choose(Kind::Video, format);
            panel
                .session
                .set_destination(Destination::Folder(out.path().into()));
            assert_eq!(panel.convert().failed, [], "{format:?}");
        }
    });
}

/// With no cover and no chapters nothing feeds `ffmpeg` a metadata file.
#[test]
fn the_title_of_a_track_does_not_take_the_place_of_that_of_the_video() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("film.mkv");
        let titles = [
            "-metadata",
            "title=The Film",
            "-metadata:s:a:0",
            "title=Surround",
        ];
        film(&ffmpeg, &file, &TRACKS[..1], None, &titles);
        let mut reader = Reader::new(&lib).unwrap();
        for format in offered(&ffmpeg) {
            let out = tempfile::tempdir().unwrap();
            let mut panel = Panel::new(&ffmpeg, &lib);
            panel.session.add(std::slice::from_ref(&file));
            panel.session.choose(Kind::Video, format);
            panel
                .session
                .set_destination(Destination::Folder(out.path().into()));
            let summary = panel.convert();
            assert_eq!(summary.failed, [], "{format:?}");
            let facts = reader
                .media(&summary.made[0], &AtomicBool::new(false))
                .unwrap();
            let title = facts
                .tags
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("title"));
            assert_eq!(title.map(|t| t.1.as_str()), Some("The Film"), "{format:?}");
        }
    });
}

#[test]
fn a_track_that_cannot_be_read_does_not_stop_the_others() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("film.mkv");
        film(&ffmpeg, &file, &TRACKS[..2], Some(0), &["-c:a:1", "ac3"]);
        // A codec that nothing knows.
        let mut bytes = fs::read(&file).unwrap();
        let at = bytes.windows(5).position(|w| w == b"A_AC3").unwrap();
        bytes[at..at + 5].copy_from_slice(b"A_XY9");
        fs::write(&file, bytes).unwrap();
        for format in [Format::M4a, Format::Flac] {
            let out = tempfile::tempdir().unwrap();
            let mut panel = Panel::new(&ffmpeg, &lib);
            panel.session.add(std::slice::from_ref(&file));
            panel.session.choose(Kind::Video, format);
            panel
                .session
                .set_destination(Destination::Folder(out.path().into()));
            let summary = panel.convert();
            assert_eq!(summary.failed, [], "{format:?}");
            assert_eq!(tone_of(&ffmpeg, &summary.made[0]), [TRACKS[0]]);
        }
    });
}

/// The time a long video takes, beside the same `ffmpeg` run by hand. `LANTERNA_FILM` names it.
#[test]
#[ignore = "a long video is needed"]
fn speed_of_the_sound_of_a_film() {
    let film = PathBuf::from(std::env::var_os("LANTERNA_FILM").expect("LANTERNA_FILM"));
    with_tools(move |ffmpeg, lib| {
        for (format, to, args) in [
            (Format::M4a, "m4a", "-c:a copy -movflags +faststart -f ipod"),
            (
                Format::Mp3,
                "mp3",
                "-c:a libmp3lame -q:a 0 -id3v2_version 3 -f mp3",
            ),
        ] {
            let out = tempfile::tempdir().unwrap();
            let by_hand = out.path().join(format!("by-hand.{to}"));
            let mut command = vec!["-map", "0:a:0", "-threads", "1"];
            command.extend(args.split(' '));
            let start = Instant::now();
            run(&ffmpeg, &film, &command, &by_hand);
            let hand = start.elapsed();
            let mut panel = Panel::new(&ffmpeg, &lib);
            panel.longest = Duration::from_secs(900);
            panel.session.add(std::slice::from_ref(&film));
            panel.session.choose(Kind::Video, format);
            panel
                .session
                .set_destination(Destination::Folder(out.path().into()));
            let start = Instant::now();
            let summary = panel.convert();
            let ours = start.elapsed();
            assert_eq!(summary.failed, []);
            let bytes = fs::metadata(&summary.made[0]).unwrap().len();
            println!("{format:?}: {ours:.2?} ({hand:.2?} by hand), {bytes} bytes");
        }
    });
}

#[test]
fn a_session_converts_with_the_real_tools() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let song = dir.path().join("song.m4a");
        fs::write(&song, include_bytes!("fixtures/convert/chapters.m4a")).unwrap();
        let tools = Tools {
            ffmpeg: Some(ffmpeg),
            mpv: Some(lib),
            cache_dir: cache.path().to_path_buf(),
        };
        let mut session = Session::new(tools, Saved::default());
        let (wake, woken) = channel();
        session.set_waker(move || {
            let _ = wake.send(());
        });
        assert_eq!(session.add(&[song]).new, 1);
        let deadline = Instant::now() + LONGEST;
        let mut notices = Vec::new();
        while notices.is_empty() {
            notices = session.poll();
            // Nothing can start before `ffmpeg` has said what it writes.
            if session.view().can_start {
                assert_eq!(session.start(), Start::Checking);
            }
            assert!(Instant::now() < deadline, "{:?}", session.view());
            let _ = woken.recv_timeout(Duration::from_millis(20));
        }
        assert_eq!(notices, [Notice::Finished { made: 1, failed: 0 }]);
        assert!(dir.path().join("song.mp3").is_file());
    });
}

#[test]
fn three_songs_become_wav_with_their_tags() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        // Names that must not be taken for options or lose a letter.
        let songs = [
            ("-first \u{1F3B5}.mp4", "aac", "Alpha song"),
            ("second.mov", "ac3", "Beta song"),
            ("third.mp4", "aac", "Gamma song"),
        ]
        .map(|(name, codec, title)| {
            let path = dir.path().join(name);
            encode(&ffmpeg, &sound, codec, title, &path);
            (path, title)
        });
        let files: Vec<PathBuf> = songs.iter().map(|s| s.0.clone()).collect();
        let before: Vec<Vec<u8>> = files.iter().map(|f| fs::read(f).unwrap()).collect();

        let dest = Destination::Folder(out.path().to_path_buf());
        let (summary, _) = convert(&ffmpeg, &lib, cache.path(), &files, dest);
        assert_eq!(summary.failed, []);
        let made = ["-first \u{1F3B5}.wav", "second.wav", "third.wav"].map(|n| out.path().join(n));
        assert_eq!(summary.made, made);
        assert_eq!((summary.skipped, summary.not_smaller), (0, 0));
        assert!(!summary.cancelled);
        assert_eq!(files_in(out.path()), 3);
        assert_eq!(files_in(&cache.path().join("convert")), 0);

        let mut reader = Reader::new(&lib).unwrap();
        for (path, (_, title)) in made.iter().zip(&songs) {
            assert!((1.9..2.2).contains(&seconds(&mut reader, path)));
            let bytes = fs::read(path).unwrap();
            for tag in [title.as_bytes(), b"The Lanterns"] {
                assert!(bytes.windows(tag.len()).any(|w| w == tag), "{title}");
            }
        }
        for (file, before) in files.iter().zip(&before) {
            assert!(fs::read(file).unwrap() == *before, "{file:?} was changed");
        }
    });
}

#[test]
fn sounds_with_a_guessed_duration_are_converted_whole() {
    with_tools(|ffmpeg, lib| {
        let cache = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let fixtures = common::paths::repo_root().join("core/tests/fixtures/convert");
        // None, or one far too short, is what each says of its duration.
        let sounds = [
            ("loudfirst.mp3", 20.0),
            ("loudfirst.aac", 20.0),
            ("nototal.flac", 10.0),
            ("nototal.webm", 10.0),
        ];
        for (name, length) in sounds {
            let dest = Destination::Folder(out.path().to_path_buf());
            let files = [fixtures.join(name)];
            let (summary, share) = convert(&ffmpeg, &lib, cache.path(), &files, dest);
            assert_eq!(summary.failed, [], "{name}");
            assert!(share < 1.0, "{name}: {share}");
            let mut reader = Reader::new(&lib).unwrap();
            let got = seconds(&mut reader, &summary.made[0]);
            assert!((got - length).abs() < 0.2, "{name}: {got}");
        }
    });
}

/// An AAC song of noise as `output`, long enough for half of it to be a long way in.
fn long_song(ffmpeg: &Path, dir: &Path, name: &str) -> PathBuf {
    let sound = dir.join("noise.wav");
    noise(&sound, 30);
    let path = dir.join(name);
    encode(ffmpeg, &sound, "aac", "Long", &path);
    path
}

/// Keeps `length` bytes of `path` from `start` on from being read while the result lives.
#[cfg(windows)]
#[allow(unsafe_code)]
fn unreadable(path: &Path, start: u32, length: u32) -> fs::File {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::LockFile;

    let file = fs::File::open(path).unwrap();
    // SAFETY: the handle is that of `file`, open here; the lock ends when it is closed.
    unsafe { LockFile(HANDLE(file.as_raw_handle()), start, 0, length, 0) }.unwrap();
    file
}

// Elsewhere a file cannot be locked against being read.
#[cfg(windows)]
#[test]
fn a_source_that_cannot_be_read_to_the_end_makes_no_file() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        // The end of one, and a few pages in the middle of the other.
        for (name, length) in [("tail.aac", u32::MAX / 2), ("hole.mp4", 8192)] {
            let out = tempfile::tempdir().unwrap();
            let song = long_song(&ffmpeg, dir.path(), name);
            let half = u32::try_from(fs::metadata(&song).unwrap().len() / 2).unwrap();
            let held = unreadable(&song, half, length);
            let dest = Destination::Folder(out.path().to_path_buf());
            let files = [song.clone()];
            let (summary, _) = convert(&ffmpeg, &lib, cache.path(), &files, dest);
            drop(held);
            assert_eq!(summary.made, [] as [PathBuf; 0], "{name}");
            assert!(
                matches!(
                    &summary.failed[..],
                    [(file, Failure::Refused(Refusal::Unreadable(_)))] if *file == song
                ),
                "{name}: {:?}",
                summary.failed
            );
            assert_eq!(files_in(out.path()), 0, "{name}");
        }
    });
}

#[test]
fn a_source_cut_in_half_is_converted_as_far_as_it_goes() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let aac = long_song(&ffmpeg, dir.path(), "cut.aac");
        let flac = dir.path().join("cut.flac");
        let fixtures = common::paths::repo_root().join("core/tests/fixtures/convert");
        fs::copy(fixtures.join("nototal.flac"), &flac).unwrap();
        let files = [aac, flac];
        for file in &files {
            let bytes = fs::read(file).unwrap();
            fs::write(file, &bytes[..bytes.len() / 2]).unwrap();
        }
        let dest = Destination::Folder(out.path().to_path_buf());
        let (summary, _) = convert(&ffmpeg, &lib, cache.path(), &files, dest);
        assert_eq!(summary.failed, []);
        let mut reader = Reader::new(&lib).unwrap();
        for (made, whole) in summary.made.iter().zip([30.0, 10.0]) {
            let got = seconds(&mut reader, made);
            assert!((whole * 0.3..whole * 0.7).contains(&got), "{made:?}: {got}");
        }
    });
}

/// What a user writes in a tag, to be found as it is in the new file.
const WRITTEN: &str = "Citt\u{e0} = \"gi\u{e0}\"; \u{65e5}\u{672c}\u{8a9e} #1";
const LINES: &str = "first line\nsecond = two; # three \\ end";

/// The usual tags, by name.
fn usual_tags() -> [(&'static str, &'static str); 11] {
    [
        ("album", WRITTEN),
        ("album_artist", "Various"),
        ("artist", WRITTEN),
        ("comment", LINES),
        ("composer", "Someone"),
        ("date", "2001"),
        ("disc", "1"),
        ("genre", "Rock"),
        ("lyrics", LINES),
        ("title", WRITTEN),
        ("track", "3"),
    ]
}

/// A PNG of noise, which hardly gets smaller.
fn png_of(path: &Path, width: u32, height: u32) {
    let mut state = 1u32;
    let pixels: Vec<u8> = (0..width * height * 3)
        .map(|_| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 24) as u8
        })
        .collect();
    let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&pixels)
        .unwrap();
}

/// A small JPEG in `dir`.
fn jpeg(ffmpeg: &Path, dir: &Path) -> PathBuf {
    let png = dir.join("cover.png");
    png_of(&png, 64, 48);
    let jpeg = dir.join("cover.jpg");
    run(ffmpeg, &png, &["-c:v", "mjpeg", "-f", "image2pipe"], &jpeg);
    jpeg
}

/// The bytes of the first picture of `path`, if it has one.
fn picture_of(ffmpeg: &Path, path: &Path) -> Option<Vec<u8>> {
    let out = Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-c", "copy", "-frames:v", "1"])
        .args(["-f", "image2pipe", "pipe:1"])
        .output()
        .unwrap();
    out.status.success().then_some(out.stdout)
}

/// The metadata file that puts `image`, a JPEG, into an Ogg file.
fn picture_tag(image: &[u8]) -> String {
    let mut block = Vec::new();
    for field in [3, 10] {
        block.extend(u32::to_be_bytes(field));
    }
    block.extend(b"image/jpeg");
    for field in [0, 64, 48, 24, 0, image.len() as u32] {
        block.extend(field.to_be_bytes());
    }
    block.extend(image);
    let digits = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::from(";FFMETADATA1\nMETADATA_BLOCK_PICTURE=");
    for chunk in block.chunks(3) {
        let mut three = [0; 4];
        three[1..=chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes(three);
        for n in 0..4 {
            match n <= chunk.len() {
                true => text.push(digits[(bits >> (18 - 6 * n)) as usize & 63].into()),
                false => text.push_str("\\="),
            }
        }
    }
    text + "\n"
}

/// A song made of the WAV `sound`, with `tags` and, when there is one, `cover`.
fn tagged(ffmpeg: &Path, sound: &Path, cover: Option<&Path>, tags: &[(&str, &str)], output: &Path) {
    let extension = output.extension().unwrap().to_str().unwrap();
    let codec = match extension {
        "mp3" => "libmp3lame",
        "m4a" => "aac",
        "opus" => "libopus",
        _ => "flac",
    };
    let mut command = Command::new(ffmpeg);
    command
        .args(["-nostdin", "-v", "error", "-y", "-i"])
        .arg(sound);
    let metadata = output.with_extension("meta");
    match cover {
        // Which cannot be given a picture by copying it.
        Some(cover) if extension == "opus" => {
            fs::write(&metadata, picture_tag(&fs::read(cover).unwrap())).unwrap();
            command.args(["-f", "ffmetadata", "-i"]).arg(&metadata);
            command.args(["-map", "0", "-map_metadata:s:a", "1:g"]);
        }
        Some(cover) => {
            command.arg("-i").arg(cover);
            command.args(["-map", "0", "-map", "1", "-c:v", "copy"]);
            command.args(["-disposition:v", "attached_pic"]);
        }
        None => {}
    }
    for (name, value) in tags {
        command.arg("-metadata").arg(format!("{name}={value}"));
    }
    command.args(["-c:a", codec]).arg(output);
    assert!(command.status().unwrap().success(), "{output:?}");
}

/// The tags the reader finds in `path`, by name.
fn tags_of(reader: &mut Reader, path: &Path) -> Vec<(String, String)> {
    let mut tags = reader.media(path, &AtomicBool::new(false)).unwrap().tags;
    for tag in &mut tags {
        tag.0.make_ascii_lowercase();
    }
    tags.sort();
    tags
}

fn owned(tags: &[(&str, &str)]) -> Vec<(String, String)> {
    tags.iter()
        .map(|&(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

/// Converts `file` to `format` into a folder of its own, below High so that a lossy source is
/// encoded again.
fn made_from(ffmpeg: &Path, lib: &Arc<MpvLib>, file: &Path, format: Format, out: &Path) -> Summary {
    let choice = Choice {
        format,
        quality: Quality::Medium,
    };
    let dest = Destination::Folder(out.to_path_buf());
    let cache = tempfile::tempdir().unwrap();
    let files = [file.to_path_buf()];
    convert_to(choice, ffmpeg, lib, cache.path(), &files, dest).0
}

fn lost(summary: &Summary) -> Vec<Loss> {
    summary.lost.iter().map(|l| l.1).collect()
}

#[test]
fn tags_and_the_cover_are_in_every_format_that_holds_them() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        let cover = jpeg(&ffmpeg, dir.path());
        let image = fs::read(&cover).unwrap();
        let mut reader = Reader::new(&lib).unwrap();
        let mut wrong = Vec::new();
        for extension in ["flac", "mp3", "m4a", "opus"] {
            let source = dir.path().join(format!("song.{extension}"));
            tagged(&ffmpeg, &sound, Some(&cover), &usual_tags(), &source);
            assert_eq!(tags_of(&mut reader, &source), owned(&usual_tags()));
            assert!(picture_of(&ffmpeg, &source) == Some(image.clone()));
            for format in offered(&ffmpeg) {
                let what = format!("{extension} to {format:?}");
                let out = tempfile::tempdir().unwrap();
                let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
                assert_eq!(summary.failed, [], "{what}");
                // A FLAC is one at any quality.
                if extension == "flac" && format == Format::Flac {
                    assert_eq!(summary.skipped, 1);
                    continue;
                }
                let wav = format == Format::Wav;
                let mut expected = owned(&usual_tags());
                if wav {
                    expected.retain(|(name, _)| {
                        !["album_artist", "composer", "disc", "lyrics"].contains(&name.as_str())
                    });
                }
                let got = tags_of(&mut reader, &summary.made[0]);
                if got != expected {
                    wrong.push(format!("{what}: {got:?}"));
                }
                let picture = picture_of(&ffmpeg, &summary.made[0]);
                if picture != (!wav).then(|| image.clone()) {
                    wrong.push(format!("{what}: picture of {:?}", picture.map(|p| p.len())));
                }
                let expected: &[Loss] = match wav {
                    true => &[Loss::Cover, Loss::Tags],
                    false => &[],
                };
                if lost(&summary) != expected {
                    wrong.push(format!("{what}: lost {:?}", lost(&summary)));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}

/// An MP3 with an ID3v2.3 tag of `frames`: the name, what comes before the text and the text.
fn id3(ffmpeg: &Path, sound: &Path, path: &Path, frames: &[(&str, &[u8], &str)]) {
    let plain = path.with_extension("plain");
    bare_mp3(ffmpeg, sound, &plain);
    let mut tag = Vec::new();
    for &(name, head, text) in frames {
        tag.extend(name.as_bytes());
        tag.extend(((head.len() + text.len()) as u32).to_be_bytes());
        tag.extend([0, 0]);
        tag.extend(head);
        tag.extend(text.as_bytes());
    }
    let mut file = b"ID3\x03\x00\x00".to_vec();
    // Seven bits to a byte.
    file.extend([21, 14, 7, 0].map(|shift| (tag.len() >> shift) as u8 & 127));
    file.extend(tag);
    file.extend(fs::read(plain).unwrap());
    fs::write(path, file).unwrap();
}

/// An MP3 without any tag.
fn bare_mp3(ffmpeg: &Path, sound: &Path, path: &Path) {
    let args = ["-c:a", "libmp3lame", "-map_metadata", "-1"];
    let untagged = ["-id3v2_version", "0", "-f", "mp3"];
    run(ffmpeg, sound, &[args, untagged].concat(), path);
}

/// The text frames that say a language, which most taggers write comment and lyrics in.
const ENGLISH: &[u8] = b"\x03eng\x00";
const ITALIAN: &[u8] = b"\x03ita\x00";

#[test]
fn a_comment_and_lyrics_kept_by_language_stay() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        let source = dir.path().join("song.mp3");
        let frames = [
            ("TIT2", &b"\x03"[..], "Title"),
            ("COMM", ENGLISH, LINES),
            ("USLT", ENGLISH, LINES),
        ];
        id3(&ffmpeg, &sound, &source, &frames);
        let mut reader = Reader::new(&lib).unwrap();
        let by_language = [
            ("comment-eng", LINES),
            ("lyrics-eng", LINES),
            ("title", "Title"),
        ];
        assert_eq!(tags_of(&mut reader, &source), owned(&by_language));
        let plain = [("comment", LINES), ("lyrics", LINES), ("title", "Title")];
        for format in offered(&ffmpeg) {
            let out = tempfile::tempdir().unwrap();
            let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
            assert_eq!(summary.failed, [], "{format:?}");
            let expected = match format {
                Format::Mp3 | Format::Aiff => owned(&by_language),
                Format::Wav => owned(&[plain[0], plain[2]]),
                _ => owned(&plain),
            };
            assert_eq!(
                tags_of(&mut reader, &summary.made[0]),
                expected,
                "{format:?}"
            );
            let told = lost(&summary).contains(&Loss::Tags);
            assert_eq!(told, format == Format::Wav, "{format:?}");
        }
    });
}

/// Windows bounds a command line at 32,767 characters, quoting included.
#[test]
fn long_tags_never_fail_a_file() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        let mut reader = Reader::new(&lib).unwrap();
        let long = ["a".repeat(29_000), "b".repeat(29_000)];
        let quotes = "\"".repeat(20_000);
        let cases: [(&str, &[(&str, &str)]); 2] = [
            ("long.mp3", &[("comment", &long[0]), ("lyrics", &long[1])]),
            ("quotes.mp3", &[("comment", &quotes)]),
        ];
        for (name, values) in cases {
            let source = dir.path().join(name);
            let frames: Vec<_> = values
                .iter()
                .map(|&(tag, text)| match tag {
                    "comment" => ("COMM", ENGLISH, text),
                    _ => ("USLT", ENGLISH, text),
                })
                .collect();
            id3(&ffmpeg, &sound, &source, &frames);
            for format in offered(&ffmpeg) {
                let what = format!("{name} to {format:?}");
                let out = tempfile::tempdir().unwrap();
                let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
                assert_eq!(summary.failed, [], "{what}");
                let got = tags_of(&mut reader, &summary.made[0]);
                for &(tag, text) in values {
                    let kept = got.iter().any(|(n, v)| n.starts_with(tag) && v == text);
                    // A WAV has no place for lyrics.
                    assert_eq!(kept, format != Format::Wav || tag != "lyrics", "{what}");
                }
                let told = lost(&summary).contains(&Loss::Tags);
                let without_lyrics = format == Format::Wav && values.len() > 1;
                assert_eq!(told, without_lyrics, "{what}");
            }
        }
    });
}

#[test]
fn a_second_language_that_is_not_carried_is_reported() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        let source = dir.path().join("song.mp3");
        let frames = [("COMM", ENGLISH, "hello"), ("COMM", ITALIAN, "ciao")];
        id3(&ffmpeg, &sound, &source, &frames);
        for format in offered(&ffmpeg) {
            let out = tempfile::tempdir().unwrap();
            let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
            assert_eq!(summary.failed, [], "{format:?}");
            let one = matches!(format, Format::M4a | Format::Alac | Format::Wav);
            assert_eq!(lost(&summary).contains(&Loss::Tags), one, "{format:?}");
        }
    });
}

/// Whether `ffmpeg` shows these very bytes among what it knows of `path`.
fn shows(ffmpeg: &Path, path: &Path, bytes: &[u8]) -> bool {
    let out = Command::new(ffmpeg)
        .args(["-nostdin", "-hide_banner", "-i"])
        .arg(path)
        .output()
        .unwrap();
    out.stderr.windows(bytes.len()).any(|w| w == bytes)
}

/// ID3v1 and careless taggers write Latin-1, which `ffmpeg` carries over byte by byte.
#[test]
fn text_that_is_not_utf8_comes_out_as_utf8() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        let old = dir.path().join("old.mp3");
        bare_mp3(&ffmpeg, &sound, &old);
        let mut bytes = fs::read(&old).unwrap();
        bytes.extend(b"TAG");
        let field = |text: &[u8], length: usize| {
            let mut field = text.to_vec();
            field.resize(length, 0);
            field
        };
        bytes.extend(field(b"Titolo \xe0", 30));
        bytes.extend(field(b"Perch\xe9", 30));
        bytes.extend(field(b"", 30 + 4 + 30));
        bytes.push(255);
        fs::write(&old, bytes).unwrap();
        let flac = dir.path().join("latin.flac");
        let tags = [("title", "Titolo QQ"), ("artist", "PerchQQ")];
        tagged(&ffmpeg, &sound, None, &tags, &flac);
        let mut bytes = fs::read(&flac).unwrap();
        for latin in [(b"o QQ", b"o \xe0 "), (b"chQQ", b"ch\xe9 ")] {
            let at = bytes.windows(4).position(|w| w == latin.0).unwrap();
            bytes[at..at + 4].copy_from_slice(latin.1);
        }
        fs::write(&flac, bytes).unwrap();
        let mut wrong = Vec::new();
        for source in [old, flac] {
            for format in offered(&ffmpeg) {
                let what = format!("{source:?} to {format:?}");
                let out = tempfile::tempdir().unwrap();
                let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
                assert_eq!(summary.failed, [], "{what}");
                if summary.skipped == 1 {
                    continue;
                }
                for text in ["Titolo \u{e0}", "Perch\u{e9}"] {
                    if !shows(&ffmpeg, &summary.made[0], text.as_bytes()) {
                        wrong.push(format!("{what}: no {text}"));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}

/// A Matroska file of the WAV `sound` with these pictures attached.
fn attached(ffmpeg: &Path, sound: &Path, pictures: &[(&Path, &str)], output: &Path) {
    let mut command = Command::new(ffmpeg);
    command
        .args(["-nostdin", "-v", "error", "-y", "-i"])
        .arg(sound);
    for (n, (picture, kind)) in pictures.iter().enumerate() {
        command.arg("-attach").arg(picture);
        command.arg(format!("-metadata:s:t:{n}"));
        command.arg(format!("mimetype=image/{kind}"));
        // `ffmpeg` would keep the whole path as the name.
        command.arg(format!("-metadata:s:t:{n}"));
        let name = picture.file_name().unwrap().to_str().unwrap();
        command.arg(format!("filename={name}"));
    }
    command.args(["-c:a", "flac", "-f", "matroska"]);
    assert!(command.arg(output).status().unwrap().success());
}

/// `ffmpeg` does not take a WebP or BMP attachment for a picture.
#[test]
fn an_attachment_ffmpeg_cannot_take_is_reported_and_hides_no_other() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        let cover = jpeg(&ffmpeg, dir.path());
        let image = fs::read(&cover).unwrap();
        // Only their type is looked at.
        let other = dir.path().join("other.bin");
        fs::write(&other, b"RIFF\x04\x00\x00\x00WEBP").unwrap();
        for kind in ["webp", "bmp"] {
            let alone = dir.path().join(format!("{kind}.mka"));
            attached(&ffmpeg, &sound, &[(&other, kind)], &alone);
            let both = dir.path().join(format!("{kind}-first.mka"));
            attached(&ffmpeg, &sound, &[(&other, kind), (&cover, "jpeg")], &both);
            for format in [Format::Mp3, Format::Flac, Format::Opus] {
                let what = format!("{kind} to {format:?}");
                let out = tempfile::tempdir().unwrap();
                let summary = made_from(&ffmpeg, &lib, &alone, format, out.path());
                assert_eq!(summary.failed, [], "{what}");
                assert_eq!(lost(&summary), [Loss::Cover], "{what}");
                let out = tempfile::tempdir().unwrap();
                let summary = made_from(&ffmpeg, &lib, &both, format, out.path());
                assert_eq!(lost(&summary), [], "{what}");
                let picture = picture_of(&ffmpeg, &summary.made[0]);
                assert!(picture == Some(image.clone()), "{what}");
            }
        }
    });
}

#[test]
fn tags_of_ogg_wav_aiff_and_matroska_sources_are_carried() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        let mut reader = Reader::new(&lib).unwrap();
        // What a WAV can hold, so that all four can have the same.
        let tags = [
            ("album", WRITTEN),
            ("artist", "Someone"),
            ("comment", LINES),
            ("date", "2001"),
            ("genre", "Rock"),
            ("title", WRITTEN),
            ("track", "3"),
        ];
        for name in ["song.ogg", "song.wav", "song.aiff", "song.mka"] {
            let source = dir.path().join(name);
            let codec = match name {
                "song.ogg" => "libvorbis",
                "song.wav" => "pcm_s16le",
                "song.aiff" => "pcm_s16be",
                _ => "flac",
            };
            let mut command = Command::new(&ffmpeg);
            command
                .args(["-nostdin", "-v", "error", "-y", "-i"])
                .arg(&sound);
            for (tag, value) in tags {
                command.arg("-metadata").arg(format!("{tag}={value}"));
            }
            command.args(["-c:a", codec]);
            if name == "song.aiff" {
                command.args(["-write_id3v2", "1"]);
            }
            if name == "song.mka" {
                command.args(["-f", "matroska"]);
            }
            assert!(command.arg(&source).status().unwrap().success(), "{name}");
            for format in offered(&ffmpeg) {
                let what = format!("{name} to {format:?}");
                let out = tempfile::tempdir().unwrap();
                let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
                assert_eq!(summary.failed, [], "{what}");
                if summary.skipped == 1 {
                    continue;
                }
                let mut got = tags_of(&mut reader, &summary.made[0]);
                // Matroska also says what wrote it and how long it is.
                got.retain(|(name, _)| tags.iter().any(|tag| tag.0 == name));
                assert_eq!(got, owned(&tags), "{what}");
                assert_eq!(lost(&summary), [], "{what}");
            }
        }
    });
}

#[test]
fn of_several_attachments_the_one_named_cover_is_kept() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        let cover = jpeg(&ffmpeg, dir.path());
        let back = dir.path().join("back.png");
        png_of(&back, 16, 16);
        let source = dir.path().join("song.mka");
        attached(
            &ffmpeg,
            &sound,
            &[(&back, "png"), (&cover, "jpeg")],
            &source,
        );
        let image = fs::read(cover).unwrap();
        for format in [Format::Mp3, Format::Ogg] {
            let out = tempfile::tempdir().unwrap();
            let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
            assert_eq!(lost(&summary), [], "{format:?}");
            let picture = picture_of(&ffmpeg, &summary.made[0]);
            assert!(picture == Some(image.clone()), "{format:?}");
        }
    });
}

/// 32 MiB is the largest picture put in a tag.
#[test]
fn a_cover_of_the_largest_size_is_kept_and_one_byte_more_is_not() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        let cover = jpeg(&ffmpeg, dir.path());
        let mut image = fs::read(&cover).unwrap();
        for (size, kept) in [(32 << 20, true), ((32 << 20) + 1, false)] {
            // Still the same picture, with zeros after its end.
            image.resize(size, 0);
            fs::write(&cover, &image).unwrap();
            let source = dir.path().join(format!("{size}.mka"));
            attached(&ffmpeg, &sound, &[(&cover, "jpeg")], &source);
            for format in [Format::Opus, Format::Ogg] {
                let what = format!("{size} to {format:?}");
                let out = tempfile::tempdir().unwrap();
                let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
                assert_eq!(summary.failed, [], "{what}");
                let expected: &[Loss] = if kept { &[] } else { &[Loss::Cover] };
                assert_eq!(lost(&summary), expected, "{what}");
                let picture = picture_of(&ffmpeg, &summary.made[0]);
                assert!(picture == kept.then(|| image.clone()), "{what}");
            }
        }
        // A picture block of FLAC is under 16 MiB, 42 bytes of which say what the picture is.
        let most = (16 << 20) - 1 - 42;
        for (size, kept) in [(most, true), (most + 1, false)] {
            image.resize(size, 0);
            fs::write(&cover, &image).unwrap();
            let source = dir.path().join(format!("{size}.mka"));
            attached(&ffmpeg, &sound, &[(&cover, "jpeg")], &source);
            let out = tempfile::tempdir().unwrap();
            let summary = made_from(&ffmpeg, &lib, &source, Format::Flac, out.path());
            assert_eq!(summary.failed, [], "{size}");
            let expected: &[Loss] = if kept { &[] } else { &[Loss::Cover] };
            assert_eq!(lost(&summary), expected, "{size}");
            let picture = picture_of(&ffmpeg, &summary.made[0]);
            assert!(picture == kept.then(|| image.clone()), "{size}");
        }
    });
}

#[test]
fn the_front_cover_is_the_one_kept() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        let front = jpeg(&ffmpeg, dir.path());
        let back = dir.path().join("cover.png");
        let source = dir.path().join("song.flac");
        let mut command = Command::new(&ffmpeg);
        command.args(["-nostdin", "-v", "error", "-i"]).arg(&sound);
        command.arg("-i").arg(&back).arg("-i").arg(&front);
        command.args(["-map", "0", "-map", "1", "-map", "2", "-c:v", "copy"]);
        command.args(["-disposition:v", "attached_pic"]);
        command.args(["-metadata:s:v:0", "comment=Cover (back)"]);
        command.args(["-metadata:s:v:1", "comment=Cover (front)"]);
        assert!(command.arg(&source).status().unwrap().success());
        let image = fs::read(front).unwrap();
        for format in [Format::Mp3, Format::M4a, Format::Ogg] {
            let out = tempfile::tempdir().unwrap();
            let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
            assert_eq!(summary.failed, [], "{format:?}");
            assert_eq!(lost(&summary), [], "{format:?}");
            let picture = picture_of(&ffmpeg, &summary.made[0]);
            assert!(picture == Some(image.clone()), "{format:?}");
        }
    });
}

/// mpv reads a Matroska file itself, and gives its attachments no stream number.
#[test]
fn the_cover_attached_to_a_matroska_file_is_kept() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        let cover = jpeg(&ffmpeg, dir.path());
        let source = dir.path().join("song.mka");
        let mut command = Command::new(&ffmpeg);
        command.args(["-nostdin", "-v", "error", "-i"]).arg(&sound);
        command.arg("-attach").arg(&cover);
        command.args(["-metadata:s:t", "mimetype=image/jpeg"]);
        command.args(["-c:a", "flac", "-f", "matroska"]);
        assert!(command.arg(&source).status().unwrap().success());
        let image = fs::read(cover).unwrap();
        for format in [Format::Mp3, Format::Opus] {
            let out = tempfile::tempdir().unwrap();
            let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
            assert_eq!(summary.failed, [], "{format:?}");
            let picture = picture_of(&ffmpeg, &summary.made[0]);
            assert!(picture == Some(image.clone()), "{format:?}");
        }
    });
}

#[test]
fn a_tag_that_is_no_text_does_not_stop_a_file() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        let source = dir.path().join("song.flac");
        let tags = [("title", "Title"), ("genre", "QQQQ"), ("composer", "")];
        tagged(&ffmpeg, &sound, None, &tags, &source);
        let mut bytes = fs::read(&source).unwrap();
        let at = bytes.windows(4).position(|w| w == b"QQQQ").unwrap();
        bytes[at..at + 4].copy_from_slice(&[0xFF, 0xFE, 0xC3, 0x28]);
        fs::write(&source, bytes).unwrap();
        for format in offered(&ffmpeg) {
            if format == Format::Flac {
                continue;
            }
            let out = tempfile::tempdir().unwrap();
            let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
            assert_eq!(summary.failed, [], "{format:?}");
        }
    });
}

/// `cargo test --release -p lanterna-core --test convert album -- --ignored --nocapture`.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_an_album_to_opus_with_and_without_its_cover() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 240);
        let cover = dir.path().join("large.png");
        png_of(&cover, 1_400, 1_250);
        println!("cover: {} bytes", fs::metadata(&cover).unwrap().len());
        for (name, cover) in [("with", Some(cover.as_path())), ("without", None)] {
            let first = dir.path().join(format!("{name}0.flac"));
            tagged(&ffmpeg, &sound, cover, &usual_tags(), &first);
            let mut files = vec![first.clone()];
            for n in 1..12 {
                let path = dir.path().join(format!("{name}{n}.flac"));
                fs::hard_link(&first, &path).unwrap();
                files.push(path);
            }
            let choice = Choice {
                format: Format::Opus,
                quality: Quality::High,
            };
            let mut times: Vec<f64> = (0..3)
                .map(|_| {
                    let out = tempfile::tempdir().unwrap();
                    let dest = Destination::Folder(out.path().to_path_buf());
                    let start = Instant::now();
                    let (summary, _) =
                        convert_to(choice, &ffmpeg, &lib, cache.path(), &files, dest);
                    assert_eq!(summary.made.len(), 12, "{:?}", summary.failed);
                    assert_eq!(summary.lost, []);
                    start.elapsed().as_secs_f64()
                })
                .collect();
            times.sort_by(f64::total_cmp);
            println!(
                "12 songs of 4 minutes to Opus {name} cover: {:.2} s",
                times[1]
            );
        }
    });
}

/// Starts the bundled `ffmpeg` once for each file, `workers` at once, as one would by hand, with
/// `args` for the output of the extension `to`.
fn by_hand(ffmpeg: &Path, files: &[PathBuf], out: &Path, workers: usize, to: &str, args: &str) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(file) =
                    files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let mut target = out.join(file.file_name().unwrap());
                    target.set_extension(to);
                    let mut command = Command::new(ffmpeg);
                    command
                        .args(["-nostdin", "-hide_banner", "-v", "error", "-y", "-i"])
                        .arg(file)
                        .args(["-map", "0:0", "-map_metadata", "0", "-vn", "-sn", "-dn"])
                        .args(args.split(' '))
                        .arg(target);
                    // At the priority the batch gives its own, or a busy computer favours one side.
                    #[cfg(windows)]
                    if std::env::var_os("LANTERNA_SPEED_NORMAL_PRIORITY").is_none() {
                        use std::os::windows::process::CommandExt;
                        command.creation_flags(0x0000_4000);
                    }
                    assert!(command.status().unwrap().success());
                }
            });
        }
    });
}

/// Times `files` through the batch and by hand, `runs` times each, and prints the medians.
fn against_by_hand(
    ffmpeg: &Path,
    lib: &Arc<MpvLib>,
    files: &[PathBuf],
    format: Format,
    args: &str,
    runs: usize,
) {
    let cache = tempfile::tempdir().unwrap();
    let choice = Choice {
        format,
        quality: Quality::High,
    };
    let workers = Limits::of_this_computer().light;
    let (mut batch, mut hand) = (Vec::new(), Vec::new());
    for run in 0..runs {
        let out = tempfile::tempdir().unwrap();
        let start = Instant::now();
        by_hand(ffmpeg, files, out.path(), workers, format.extension(), args);
        hand.push(start.elapsed().as_secs_f64());
        drop(out);

        let out = tempfile::tempdir().unwrap();
        let dest = Destination::Folder(out.path().to_path_buf());
        let start = Instant::now();
        let (summary, _) = convert_to(choice, ffmpeg, lib, cache.path(), files, dest);
        batch.push(start.elapsed().as_secs_f64());
        assert_eq!(summary.made.len(), files.len(), "{:?}", summary.failed);
        println!(
            "run {run}: by hand {:.2} s, batch {:.2} s",
            hand[run], batch[run]
        );
    }
    for times in [&mut hand, &mut batch] {
        times.sort_by(f64::total_cmp);
    }
    println!(
        "{format:?}, {} files, {workers} at once, medians: by hand {:.2} s, batch {:.2} s, {:+.1}%",
        files.len(),
        hand[runs / 2],
        batch[runs / 2],
        (batch[runs / 2] / hand[runs / 2] - 1.0) * 100.0
    );
}

/// A hundred names for the song `first`.
fn a_hundred(first: &Path) -> Vec<PathBuf> {
    let extension = first.extension().unwrap().to_str().unwrap();
    let mut files = vec![first.to_path_buf()];
    for n in 1..100 {
        let path = first.with_file_name(format!("song{n}.{extension}"));
        fs::hard_link(first, &path).unwrap();
        files.push(path);
    }
    files
}

/// `cargo test --release -p lanterna-core --test convert speed -- --ignored --nocapture`.
/// `LANTERNA_SPEED_NORMAL_PRIORITY=1` runs the loop by hand at normal priority.
#[test]
#[ignore = "a measure, not a check"]
fn speed_against_a_loop_by_hand() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 30);
        let first = dir.path().join("song0.mp4");
        encode(&ffmpeg, &sound, "aac", "Song", &first);
        let args = "-c:a pcm_s16le -threads 1 -rf64 auto -f wav";
        against_by_hand(&ffmpeg, &lib, &a_hundred(&first), Format::Wav, args, 5);
    });
}

/// Songs of four minutes from FLAC to MP3 at High.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_flac_to_mp3_against_a_loop_by_hand() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 240);
        let first = dir.path().join("song0.flac");
        encode(&ffmpeg, &sound, "flac", "Song", &first);
        let args = "-c:a libmp3lame -q:a 0 -threads 1 -id3v2_version 3 -f mp3";
        against_by_hand(&ffmpeg, &lib, &a_hundred(&first), Format::Mp3, args, 3);
    });
}

/// Whether this `ffmpeg` says when each stream starts, which one older than version 8 does not.
fn says_when_streams_start(ffmpeg: &Path, late: &Path) -> bool {
    let header = Command::new(ffmpeg)
        .args(["-hide_banner", "-i"])
        .arg(late)
        .output()
        .unwrap();
    let says = String::from_utf8_lossy(&header.stderr)
        .lines()
        .any(|line| line.contains("Audio:") && line.contains(", start "));
    if !says {
        common::mpv::missing_tool("this ffmpeg does not say when a stream starts");
    }
    says
}

/// A video at `path` whose sound, one second of noise in `codec`, starts `late` seconds after the
/// picture, with a chapter at the start and one half a second into the sound, counted from the
/// picture. A TS holds no picture this `ffmpeg` can write, so it has a second track that starts
/// with the file, which itself starts at ten hours.
fn late_film(ffmpeg: &Path, path: &Path, codec: &str, late: f64) {
    let scratch = tempfile::tempdir().unwrap();
    let wav = scratch.path().join("noise.wav");
    noise(&wav, 1);
    let list = scratch.path().join("list.txt");
    fs::write(&list, chapter_list(&[0, (late * 1000.0) as u32 + 500])).unwrap();
    let mut command = Command::new(ffmpeg);
    command.args(["-nostdin", "-v", "error"]);
    let ts = path.extension().is_some_and(|e| e == "ts");
    if ts {
        command.arg("-i").arg(&wav);
    } else {
        let frame = scratch.path().join("frame.png");
        png_of(&frame, 64, 48);
        let frames = scratch.path().join("frames");
        // The picture lasts as long as the sound does.
        let count = (late * 10.0) as usize + 10;
        fs::write(&frames, fs::read(&frame).unwrap().repeat(count)).unwrap();
        command.args(["-f", "image2pipe", "-framerate", "10", "-i"]);
        command.arg(&frames);
    }
    command
        .args(["-itsoffset", &late.to_string(), "-i"])
        .arg(&wav);
    command.args(["-f", "ffmetadata", "-i"]).arg(&list);
    if ts {
        // A TS marks no default track: the late one is first.
        command.args(["-map", "1:a", "-map", "0", "-c:a", codec]);
        command.args(["-output_ts_offset", "36000"]);
    } else {
        command.args(["-map", "0", "-map", "1:a", "-c:v", "copy", "-c:a", codec]);
    }
    command.args(["-map_chapters", "2"]);
    assert!(command.arg(path).status().unwrap().success(), "{path:?}");
}

/// How long the sound of `path` lasts once decoded, and when it is first heard, in seconds.
fn length_and_onset(ffmpeg: &Path, path: &Path) -> (f64, f64) {
    let scratch = tempfile::tempdir().unwrap();
    let channels = heard(ffmpeg, path, &scratch.path().join("heard.wav"));
    let samples = &channels[0].samples;
    let first = samples.iter().position(|s| s.abs() > 200_000);
    let rate = 48_000.0;
    (
        samples.len() as f64 / rate,
        first.unwrap_or(samples.len()) as f64 / rate,
    )
}

fn chapter_starts(reader: &mut Reader, path: &Path) -> Vec<f64> {
    let facts = reader.media(path, &AtomicBool::new(false)).unwrap();
    facts.chapters.iter().map(|chapter| chapter.start).collect()
}

fn are_near(found: &[f64], wanted: &[f64]) -> bool {
    found.len() == wanted.len() && found.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 0.07)
}

/// Converts the video `file` to `format` at `quality` into `out`, and the new file.
fn sound_of(panel: &mut Panel, file: &Path, choice: Choice, out: &Path) -> PathBuf {
    panel.session.add(std::slice::from_ref(&file.to_path_buf()));
    panel.session.choose(Kind::Video, choice.format);
    panel.session.set_quality(Kind::Video, choice.quality);
    let dest = Destination::Folder(out.to_path_buf());
    panel.session.set_destination(dest);
    let summary = panel.convert();
    assert_eq!(summary.failed, [], "{file:?} {choice:?}");
    summary.made[0].clone()
}

#[test]
fn a_sound_that_starts_late_begins_where_the_film_does() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let mut reader = Reader::new(&lib).unwrap();
        for name in ["film.mkv", "film.mp4", "film.ts"] {
            let file = dir.path().join(name);
            late_film(&ffmpeg, &file, "aac", 0.5);
            if !says_when_streams_start(&ffmpeg, &file) {
                return;
            }
            for format in offered(&ffmpeg) {
                let out = tempfile::tempdir().unwrap();
                // Not copied at this quality, save into a lossless format of the same codec.
                let choice = Choice {
                    format,
                    quality: Quality::Medium,
                };
                let mut panel = Panel::new(&ffmpeg, &lib);
                let made = sound_of(&mut panel, &file, choice, out.path());
                let (length, onset) = length_and_onset(&ffmpeg, &made);
                let what = format!("{name} to {format:?}: {length} s, heard at {onset}");
                assert!((length - 1.5).abs() < 0.08, "{what}");
                assert!((onset - 0.5).abs() < 0.06, "{what}");
                if name != "film.ts" && !matches!(format, Format::Flac | Format::Wav) {
                    let starts = chapter_starts(&mut reader, &made);
                    assert!(are_near(&starts, &[0.0, 1.0]), "{what}: {starts:?}");
                }
            }
        }
    });
}

/// What `ffmpeg` reads by default to learn of a file ends before such a track.
#[test]
fn a_sound_that_starts_very_late_is_found() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        for name in ["film.mkv", "film.ts"] {
            let file = dir.path().join(name);
            late_film(&ffmpeg, &file, "aac", 10.0);
            // By this run of its own, with its short look, a `ffmpeg` that can say it may not.
            let short = dir.path().join(format!("short-{name}"));
            late_film(&ffmpeg, &short, "aac", 0.5);
            if !says_when_streams_start(&ffmpeg, &short) {
                return;
            }
            let out = tempfile::tempdir().unwrap();
            let choice = Choice {
                format: Format::Wav,
                quality: Quality::High,
            };
            let mut panel = Panel::new(&ffmpeg, &lib);
            let made = sound_of(&mut panel, &file, choice, out.path());
            let (length, onset) = length_and_onset(&ffmpeg, &made);
            let what = format!("{name}: {length} s, heard at {onset}");
            assert!((length - 11.0).abs() < 0.08, "{what}");
            assert!((onset - 10.0).abs() < 0.06, "{what}");
        }
    });
}

/// What `ffmpeg` prints of the sound stream of `path`.
fn sound_line(ffmpeg: &Path, path: &Path) -> String {
    let header = Command::new(ffmpeg)
        .args(["-hide_banner", "-i"])
        .arg(path)
        .output()
        .unwrap();
    let header = String::from_utf8_lossy(&header.stderr);
    let line = header.lines().find(|line| line.contains("Audio:"));
    line.unwrap().to_string()
}

/// A copy cannot be given silence: where the new file does not keep when the sound started, the
/// chapters move with it.
#[test]
fn the_chapters_of_a_copy_follow_its_sound() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let mut reader = Reader::new(&lib).unwrap();
        // The codec, the format, the chapter times read back and whether the start is kept.
        let rows = [
            ("libmp3lame", Format::Mp3, [0.0, 0.5], false),
            ("libvorbis", Format::Ogg, [0.0, 0.5], false),
            // These keep the start, so their times stay.
            ("aac", Format::M4a, [0.0, 1.0], true),
            ("alac", Format::Alac, [0.0, 1.0], true),
            // A player counts the times of an Ogg file from where its sound starts.
            ("libopus", Format::Opus, [-0.5, 0.5], true),
        ];
        for (codec, format, starts, kept) in rows {
            if !offered(&ffmpeg).contains(&format) {
                continue;
            }
            let file = dir.path().join(format!("{codec}.mkv"));
            late_film(&ffmpeg, &file, codec, 0.5);
            if !says_when_streams_start(&ffmpeg, &file) {
                return;
            }
            let out = tempfile::tempdir().unwrap();
            let choice = Choice {
                format,
                quality: Quality::High,
            };
            let mut panel = Panel::new(&ffmpeg, &lib);
            let made = sound_of(&mut panel, &file, choice, out.path());
            let found = chapter_starts(&mut reader, &made);
            assert!(are_near(&found, &starts), "{format:?}: {found:?}");
            let (length, _) = length_and_onset(&ffmpeg, &made);
            assert!((length - 1.0).abs() < 0.08, "{format:?}: {length}");
            if kept {
                let line = sound_line(&ffmpeg, &made);
                let start = line.split_once(", start ").map(|(_, rest)| rest);
                let start = start.and_then(|rest| rest.split(' ').next()?.parse().ok());
                assert!(
                    start.is_some_and(|s: f64| (s - 0.5).abs() < 0.05),
                    "{format:?}: {line}"
                );
            }
        }
    });
}

/// A video-less file at `path` whose second track, the default one, holds `wav` in `codec` and
/// starts half a second after the first.
fn late_track(ffmpeg: &Path, path: &Path, wav: &Path, codec: &str) {
    let first = path.with_extension("first.wav");
    noise(&first, 1);
    let made = Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(&first)
        .args(["-itsoffset", "0.5", "-i"])
        .arg(wav)
        .args([
            "-map",
            "0",
            "-map",
            "1",
            "-c:a:0",
            "pcm_s16le",
            "-c:a:1",
            codec,
        ])
        .args(["-strict", "experimental"])
        .args(["-disposition:a:0", "0", "-disposition:a:1", "default"])
        .arg(path)
        .status()
        .unwrap();
    assert!(made.success(), "{path:?}");
}

#[test]
fn a_lossless_sound_that_starts_late_keeps_every_sample() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let scratch = dir.path().join("scratch.wav");
        // Where the source is in the format already, it would else be copied.
        let rows = [
            ("flac", Format::Flac, 16),
            ("flac", Format::Flac, 24),
            ("flac", Format::Alac, 16),
            ("flac", Format::Alac, 24),
            ("pcm_s16le", Format::Wav, 16),
            ("pcm_s24le", Format::Wav, 24),
            ("pcm_s16be", Format::Aiff, 16),
            ("pcm_s24be", Format::Aiff, 24),
        ];
        for (codec, format, bits) in rows {
            if !offered(&ffmpeg).contains(&format) {
                continue;
            }
            let what = format!("{codec} of {bits} bits to {format:?}");
            let channels: u16 = if codec == "flac" { 6 } else { 2 };
            let mask = if channels == 6 { 0x3F } else { 0x3 };
            let wav = dir.path().join(format!("{bits}-{channels}.wav"));
            wave(&wav, 48_000, channels, bits, Samples::Int, Some(mask));
            let file = dir.path().join(format!("{codec}-{format:?}-{bits}.mkv"));
            late_track(&ffmpeg, &file, &wav, codec);
            if !says_when_streams_start(&ffmpeg, &file) {
                return;
            }
            let out = tempfile::tempdir().unwrap();
            let choice = Choice {
                format,
                quality: Quality::High,
            };
            let mut panel = Panel::new(&ffmpeg, &lib);
            let made = sound_of(&mut panel, &file, choice, out.path());
            let original = samples(&ffmpeg, &wav, &scratch);
            let written = samples(&ffmpeg, &made, &scratch);
            // Half a second of channels of three bytes.
            let silence = 24_000 * usize::from(channels) * 3;
            assert_eq!(written.len(), silence + original.len(), "{what}");
            assert!(written[..silence].iter().all(|&b| b == 0), "{what}");
            assert!(written[silence..] == original[..], "{what}");
        }
    });
}

/// A new FLAC holds 24 bits at most, so wider samples are only kept by the copy, without the
/// silence.
#[test]
fn a_late_flac_of_32_bits_is_copied() {
    with_tools(|ffmpeg, lib| {
        if !offered(&ffmpeg).contains(&Format::Flac) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("wide.wav");
        wave(&wav, 48_000, 2, 32, Samples::Int, Some(0x3));
        let file = dir.path().join("wide.mkv");
        late_track(&ffmpeg, &file, &wav, "flac");
        if !says_when_streams_start(&ffmpeg, &file) {
            return;
        }
        let out = tempfile::tempdir().unwrap();
        let choice = Choice {
            format: Format::Flac,
            quality: Quality::High,
        };
        let mut panel = Panel::new(&ffmpeg, &lib);
        let made = sound_of(&mut panel, &file, choice, out.path());
        // No width of fewer bits is printed, and no silence is in front.
        let line = sound_line(&ffmpeg, &made);
        assert!(line.contains("s32") && !line.contains(" bit)"), "{line}");
        let scratch = dir.path().join("scratch.wav");
        assert!(samples(&ffmpeg, &made, &scratch) == samples(&ffmpeg, &wav, &scratch));
    });
}

/// A picture with soft colours and a little noise, as a photo has.
fn photo(width: u32, height: u32, alpha: bool) -> image::RgbaImage {
    let mut seed = 1u32;
    image::RgbaImage::from_fn(width, height, |x, y| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let noise = (seed >> 28) as u8;
        let see_through = alpha && (x + y) % 7 == 0;
        image::Rgba([
            (x * 200 / width) as u8 + noise,
            (y * 200 / height) as u8 + noise,
            ((x + y) / 16 % 200) as u8 + noise,
            if see_through { 0 } else { 255 },
        ])
    })
}

/// Converts the pictures `files` as `choice` says, and how the batch ends.
fn convert_pictures(
    choice: Choice,
    tools: &(PathBuf, Arc<MpvLib>),
    cache: &Path,
    files: &[PathBuf],
    dest: &Path,
) -> Summary {
    let events = EventQueue::new();
    let (wake, woken) = channel();
    events.set_waker(move || {
        let _ = wake.send(());
    });
    let choices = Choices {
        picture: choice,
        ..Choices::default()
    };
    let tools = Arc::new(Tools {
        ffmpeg: Some(tools.0.clone()),
        mpv: Some(Arc::clone(&tools.1)),
        cache_dir: cache.to_path_buf(),
    });
    fs::create_dir_all(dest).unwrap();
    let files = files.iter().map(|f| (f.clone(), Kind::Picture)).collect();
    let dest = Destination::Folder(dest.to_path_buf());
    let _batch = Batch::start(files, choices, dest, tools, Arc::clone(&events));
    let deadline = Instant::now() + Duration::from_secs(900);
    loop {
        for event in events.take() {
            if let Event::Finished(summary) = event {
                return summary;
            }
        }
        assert!(Instant::now() < deadline, "the batch does not end");
        let _ = woken.recv_timeout(Duration::from_millis(5));
    }
}

fn starts_as(format: Format, bytes: &[u8]) -> bool {
    let at = |from: usize, magic: &[u8]| bytes.get(from..from + magic.len()) == Some(magic);
    match format {
        Format::Jpg => at(0, &[0xFF, 0xD8, 0xFF]),
        Format::Png => at(0, b"\x89PNG"),
        Format::WebP => at(0, b"RIFF") && at(8, b"WEBP"),
        Format::Avif => at(4, b"ftypavif"),
        Format::Tiff => at(0, b"II*\0") || at(0, b"MM\0*"),
        Format::Bmp => at(0, b"BM"),
        Format::Gif => at(0, b"GIF8"),
        // An uncompressed true colour image.
        Format::Tga => at(2, &[2]),
        Format::Qoi => at(0, b"qoif"),
        _ => false,
    }
}

#[test]
fn thirty_mixed_pictures_go_to_every_format() {
    with_tools(|ffmpeg, lib| {
        let tools = (ffmpeg, lib);
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let originals = dir.path().join("originals");
        fs::create_dir_all(&originals).unwrap();
        let sizes = [(64, 48, false), (48, 64, false), (101, 37, true)];
        let pngs: Vec<PathBuf> = sizes
            .iter()
            .enumerate()
            .map(|(i, &(width, height, alpha))| {
                let path = originals.join(format!("o{i}.png"));
                photo(width, height, alpha).save(&path).unwrap();
                path
            })
            .collect();
        // One source of every format, of each of the three pictures.
        let mut sources = vec![(Format::Png, pngs.clone())];
        for &format in Format::all_for(Kind::Picture) {
            if format != Format::Png {
                let choice = Choice {
                    format,
                    quality: Quality::High,
                };
                let dest = originals.join(format.id());
                let summary = convert_pictures(choice, &tools, &cache, &pngs, &dest);
                assert_eq!(summary.failed, [], "{format:?}");
                sources.push((format, summary.made));
            }
        }
        for &target in Format::all_for(Kind::Picture) {
            let folder = dir.path().join(format!("to-{}", target.id()));
            fs::create_dir_all(&folder).unwrap();
            let others: Vec<&PathBuf> = sources
                .iter()
                .filter(|(format, _)| *format != target)
                .flat_map(|(_, files)| files)
                .collect();
            let mut files: Vec<PathBuf> = (0..29)
                .map(|i| {
                    let source = others[i % others.len()];
                    let extension = source.extension().unwrap().to_str().unwrap();
                    let path = folder.join(format!("p{i:02}.{extension}"));
                    fs::copy(source, &path).unwrap();
                    path
                })
                .collect();
            // Cut short, and not of the format it goes to, which would be left alone.
            let kind = if target == Format::Png {
                Format::Jpg
            } else {
                Format::Png
            };
            let whole = &sources.iter().find(|(f, _)| *f == kind).unwrap().1[0];
            let bytes = fs::read(whole).unwrap();
            let damaged = folder.join(format!("damaged.{}", kind.extension()));
            fs::write(&damaged, &bytes[..bytes.len() / 2]).unwrap();
            files.insert(7, damaged.clone());

            let choice = Choice {
                format: target,
                quality: Quality::High,
            };
            let dest = folder.join("out");
            let summary = convert_pictures(choice, &tools, &cache, &files, &dest);
            let failed: Vec<&PathBuf> = summary.failed.iter().map(|(path, _)| path).collect();
            assert_eq!(failed, [&damaged], "{target:?}: {:?}", summary.failed);
            assert_eq!(summary.made.len(), 29, "{target:?}: {summary:?}");
            assert_eq!(files_in(&dest), 29, "{target:?}");
            for made in &summary.made {
                let bytes = fs::read(made).unwrap();
                assert!(starts_as(target, &bytes), "{}", made.display());
            }
        }
        // The readers and their libmpv are gone with the batch.
        let kept: Vec<_> = fs::read_dir(&cache)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.starts_with("picture-reader-"))
            .collect();
        assert_eq!(kept, Vec::<String>::new());
    });
}

/// The time 30 photos of 12 megapixels take, from JPEG and from WebP; with `TIMED_FILE`, 30 copies
/// of that file instead, and with `TIMED_TARGET` to that format only.
#[test]
#[ignore = "measures"]
fn time_of_thirty_pictures() {
    with_tools(|ffmpeg, lib| {
        let tools = (ffmpeg, lib);
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let png = dir.path().join("a.png");
        photo(4032, 3024, false).save(&png).unwrap();
        let file = std::env::var_os("TIMED_FILE").map(PathBuf::from);
        let only = std::env::var("TIMED_TARGET").ok();
        let choice = |format| Choice {
            format,
            quality: Quality::High,
        };
        let sources = match &file {
            Some(_) => vec![None],
            None => vec![Some(Format::Jpg), Some(Format::WebP)],
        };
        for source in sources {
            let name = source.map_or("given", Format::id);
            let made = dir.path().join(format!("source-{name}"));
            let original = match source {
                Some(source) => convert_pictures(
                    choice(source),
                    &tools,
                    &cache,
                    std::slice::from_ref(&png),
                    &made,
                )
                .made
                .remove(0),
                None => {
                    fs::create_dir_all(&made).unwrap();
                    file.clone().unwrap()
                }
            };
            let extension = original.extension().unwrap().to_owned();
            let files: Vec<PathBuf> = (0..30)
                .map(|i| {
                    let path = made.join(format!("p{i:02}")).with_extension(&extension);
                    fs::copy(&original, &path).unwrap();
                    path
                })
                .collect();
            for target in [Format::Jpg, Format::WebP, Format::Avif] {
                if only.as_deref().is_some_and(|only| only != target.id()) {
                    continue;
                }
                let dest = dir.path().join(format!("{name}-{}", target.id()));
                let quality = if source == Some(target) {
                    Quality::Medium
                } else {
                    Quality::High
                };
                let choice = Choice {
                    format: target,
                    quality,
                };
                let started = Instant::now();
                let summary = convert_pictures(choice, &tools, &cache, &files, &dest);
                let took = started.elapsed();
                assert_eq!(summary.made.len(), 30, "{:?}", summary.failed);
                println!("30 {name} to {target:?}: {took:?}");
            }
        }
    });
}

/// One conversion, for a measure of its memory from outside: the file in `PEAK_SOURCE` to the
/// format of `PEAK_FORMAT`.
#[test]
#[ignore = "measures"]
fn one_picture_to_measure() {
    let (Ok(source), Ok(format)) = (std::env::var("PEAK_SOURCE"), std::env::var("PEAK_FORMAT"))
    else {
        return;
    };
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let choice = Choice {
            format: Format::from_id(&format).unwrap(),
            quality: Quality::High,
        };
        let files = [PathBuf::from(source)];
        // Kept there, when asked, to be the source of another measure.
        let dest =
            std::env::var_os("PEAK_OUT").map_or_else(|| dir.path().join("out"), PathBuf::from);
        let summary = convert_pictures(choice, &(ffmpeg, lib), dir.path(), &files, &dest);
        assert_eq!(summary.made.len(), 1, "{summary:?}");
    });
}

/// The number of frames `ffmpeg` decodes from the animation `path`, which `width` wide.
fn frames_of(ffmpeg: &Path, path: &Path, width: u32) -> usize {
    let dir = tempfile::tempdir().unwrap();
    let args = [
        "-fps_mode",
        "passthrough",
        "-c:v",
        "png",
        "-f",
        "image2pipe",
    ];
    let out = dir.path().join("frames");
    run(ffmpeg, path, &args, &out);
    let bytes = fs::read(out).unwrap();
    let mut sizes = bytes
        .windows(8)
        .enumerate()
        .filter(|(_, w)| *w == b"\x89PNG\r\n\x1a\n")
        .map(|(at, _)| u32::from_be_bytes(bytes[at + 16..at + 20].try_into().unwrap()));
    assert!(sizes.clone().all(|w| w == width), "{path:?}");
    sizes.by_ref().count()
}

#[test]
fn an_animated_gif_becomes_a_webp_and_back() {
    let film = common::paths::sample("h264-1080p.mp4", false);
    if !common::paths::sample_or_skip("h264-1080p.mp4", false) {
        return;
    }
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let gif = dir.path().join("film.gif");
        let filter = "fps=10,scale=160:90,split[a][b];[a]palettegen[p];[b][p]paletteuse";
        run(&ffmpeg, &film, &["-vf", filter, "-frames:v", "20"], &gif);
        assert_eq!(frames_of(&ffmpeg, &gif, 160), 20);
        let tools = (ffmpeg.clone(), lib);
        let cache = dir.path().join("cache");
        let mut source = gif;
        for (format, folder) in [(Format::WebP, "webp"), (Format::Gif, "gif")] {
            let choice = Choice {
                format,
                quality: Quality::Medium,
            };
            let out = dir.path().join(folder);
            let summary = convert_pictures(choice, &tools, &cache, &[source], &out);
            assert_eq!(summary.failed, [], "{format:?}");
            assert_eq!(summary.made.len(), 1);
            source = summary.made[0].clone();
            // Old builds of `ffmpeg` do not read an animated WebP.
            if format == Format::Gif || cfg!(windows) {
                assert_eq!(frames_of(&ffmpeg, &source, 160), 20, "{format:?}");
            }
        }
    });
}

/// Writes zeros over the part of `file` between two fifths of its length.
fn spoil(file: &Path, from: usize, to: usize) {
    let mut bytes = fs::read(file).unwrap();
    let length = bytes.len();
    bytes[length * from / 5..length * to / 5].fill(0);
    fs::write(file, bytes).unwrap();
}

#[test]
fn a_source_damaged_in_the_middle_is_converted_and_told() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 10);
        let source = dir.path().join("song.flac");
        run(&ffmpeg, &sound, &["-c:a", "flac"], &source);
        for format in offered(&ffmpeg) {
            if format == Format::Flac {
                continue;
            }
            let out = tempfile::tempdir().unwrap();
            let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
            assert_eq!(
                (summary.made.len(), lost(&summary)),
                (1, vec![]),
                "{format:?}"
            );
        }
        spoil(&source, 2, 3);
        for format in offered(&ffmpeg) {
            if format == Format::Flac {
                continue;
            }
            let out = tempfile::tempdir().unwrap();
            let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
            assert_eq!(summary.failed, [], "{format:?}");
            assert_eq!(lost(&summary), [Loss::Damaged], "{format:?}");
        }
    });
}

#[test]
fn a_copy_that_ends_early_is_told() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 10);
        // Samples that a WAV takes as they are, with the table of them ahead of them.
        let source = dir.path().join("song.mov");
        let args = ["-c:a", "copy", "-movflags", "+faststart"];
        run(&ffmpeg, &sound, &args, &source);
        let out = tempfile::tempdir().unwrap();
        let summary = made_from(&ffmpeg, &lib, &source, Format::Wav, out.path());
        assert_eq!((summary.made.len(), lost(&summary)), (1, vec![]));
        let bytes = fs::read(&source).unwrap();
        fs::write(&source, &bytes[..bytes.len() / 2]).unwrap();
        let out = tempfile::tempdir().unwrap();
        let summary = made_from(&ffmpeg, &lib, &source, Format::Wav, out.path());
        assert_eq!(summary.failed, []);
        assert_eq!(lost(&summary), [Loss::Damaged]);
    });
}

/// What stands after the sound of many a file, and a header that says more than the file holds,
/// as a cut without encoding leaves it, are no damage.
#[test]
fn a_tag_after_the_sound_and_a_cut_flac_are_not_damaged() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 10);
        let whole = dir.path().join("whole.flac");
        run(&ffmpeg, &sound, &["-c:a", "flac"], &whole);
        let mut tagged = fs::read(&whole).unwrap();
        tagged.extend(b"TAG");
        tagged.resize(tagged.len() + 125, 0);
        let v1 = dir.path().join("v1.flac");
        fs::write(&v1, tagged).unwrap();
        // Its header still says ten seconds.
        let cut = dir.path().join("cut.flac");
        run(&ffmpeg, &whole, &["-t", "4", "-c", "copy"], &cut);
        for source in [v1, cut] {
            for format in [Format::Wav, Format::M4a] {
                if !offered(&ffmpeg).contains(&format) {
                    continue;
                }
                let out = tempfile::tempdir().unwrap();
                let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
                assert_eq!(summary.failed, [], "{source:?} {format:?}");
                assert_eq!(lost(&summary), [], "{source:?} {format:?}");
            }
        }
    });
}

/// The length of a file may count the time before its first sample: a healthy one is not told
/// damaged.
#[test]
fn an_opus_file_that_starts_late_is_not_damaged() {
    with_tools(|ffmpeg, lib| {
        if !offered(&ffmpeg).contains(&Format::Opus) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 4);
        let black = dir.path().join("black.yuv");
        fs::write(&black, vec![128; 32 * 32 * 3 / 2 * 7 * 5]).unwrap();
        let film = dir.path().join("film.mkv");
        let status = std::process::Command::new(&ffmpeg)
            .args(["-nostdin", "-v", "error", "-f", "rawvideo"])
            .args(["-pix_fmt", "yuv420p", "-s", "32x32", "-r", "5", "-i"])
            .arg(&black)
            .args(["-itsoffset", "3", "-i"])
            .arg(&sound)
            .args([
                "-map", "0:v", "-map", "1:a", "-c:v", "mjpeg", "-c:a", "libopus",
            ])
            .arg(&film)
            .status()
            .unwrap();
        assert!(status.success());
        let source = dir.path().join("late.opus");
        run(&ffmpeg, &film, &["-map", "0:a", "-c", "copy"], &source);
        let out = tempfile::tempdir().unwrap();
        let summary = made_from(&ffmpeg, &lib, &source, Format::Wav, out.path());
        assert_eq!(summary.failed, []);
        assert_eq!(lost(&summary), []);
    });
}

/// A recording whose clock jumps says a length of hours: it is not refused for it.
#[test]
fn a_recording_whose_clock_jumps_becomes_a_short_aiff() {
    with_tools(|ffmpeg, lib| {
        if !offered(&ffmpeg).contains(&Format::Aiff) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 6);
        let mut joined = Vec::new();
        for (name, offset) in [("first.ts", "0"), ("then.ts", "40000")] {
            let part = dir.path().join(name);
            let args = ["-c:a", "aac", "-output_ts_offset", offset, "-f", "mpegts"];
            run(&ffmpeg, &sound, &args, &part);
            joined.extend(fs::read(part).unwrap());
        }
        let source = dir.path().join("recording.ts");
        fs::write(&source, joined).unwrap();
        let mut reader = Reader::new(&lib).unwrap();
        let said = reader.media(&source, &AtomicBool::new(false)).unwrap();
        assert!(said.media.duration.unwrap() > 30_000.0);
        let out = tempfile::tempdir().unwrap();
        let summary = made_from(&ffmpeg, &lib, &source, Format::Aiff, out.path());
        assert_eq!(summary.failed, []);
        assert_eq!(summary.made.len(), 1);
    });
}

/// An old library holds MP3 files whose picture is no picture: the song is made without it.
#[test]
fn a_cover_that_is_no_picture_is_left_out_and_told() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        let mut picture = b"\0image/jpeg\0\x03\0".to_vec();
        picture.resize(3000, 0x5A);
        let mut frame = b"APIC".to_vec();
        frame.extend(id3_size(picture.len()));
        frame.extend([0, 0]);
        frame.extend(picture);
        let source = dir.path().join("song.mp3");
        mp3_tagged_with(&ffmpeg, &sound, &[frame], &source);
        for format in [Format::M4a, Format::Flac, Format::Aiff, Format::Alac] {
            if !offered(&ffmpeg).contains(&format) {
                continue;
            }
            let out = tempfile::tempdir().unwrap();
            let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
            assert_eq!(summary.failed, [], "{format:?}");
            assert_eq!(lost(&summary), [Loss::Cover], "{format:?}");
        }
    });
}

/// An ID3v2.4 text frame of UTF-8.
fn id3_frame(id: &str, text: &str) -> Vec<u8> {
    let mut frame = id.as_bytes().to_vec();
    frame.extend(id3_size(text.len() + 1));
    frame.extend([0, 0, 3]);
    frame.extend(text.as_bytes());
    frame
}

fn id3_size(n: usize) -> [u8; 4] {
    [21, 14, 7, 0].map(|shift| ((n >> shift) & 0x7F) as u8)
}

/// An MP3 of `sound` whose only tag is an ID3v2.4 of `frames`.
fn mp3_tagged_with(ffmpeg: &Path, sound: &Path, frames: &[Vec<u8>], output: &Path) {
    let plain = output.with_extension("plain.mp3");
    let args = ["-c:a", "libmp3lame", "-id3v2_version", "0"];
    run(ffmpeg, sound, &args, &plain);
    let body = frames.concat();
    let mut tagged = b"ID3\x04\0\0".to_vec();
    tagged.extend(id3_size(body.len()));
    tagged.extend(body);
    tagged.extend(fs::read(plain).unwrap());
    fs::write(output, tagged).unwrap();
}

#[test]
fn every_value_of_a_tag_of_several_is_kept() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        let source = dir.path().join("song.mp3");
        let frames = [
            id3_frame("TPE1", "Alice\0Bob\0Carol"),
            id3_frame("TCOM", "Ren\u{e9}\0Zo\u{eb}"),
            id3_frame("TIT2", "One title"),
        ];
        mp3_tagged_with(&ffmpeg, &sound, &frames, &source);
        let mut reader = Reader::new(&lib).unwrap();
        let expected = [
            ("artist", "Alice;Bob;Carol"),
            ("composer", "Ren\u{e9};Zo\u{eb}"),
            ("title", "One title"),
        ];
        assert_eq!(tags_of(&mut reader, &source), owned(&expected));
        for format in [Format::Mp3, Format::M4a, Format::Flac, Format::Aiff] {
            if !offered(&ffmpeg).contains(&format) {
                continue;
            }
            let out = tempfile::tempdir().unwrap();
            let summary = made_from(&ffmpeg, &lib, &source, format, out.path());
            assert_eq!(summary.failed, [], "{format:?}");
            assert_eq!(lost(&summary), [], "{format:?}");
            let made = tags_of(&mut reader, &summary.made[0]);
            for &(name, value) in &expected {
                let tag = (name.to_string(), value.to_string());
                assert!(made.contains(&tag), "{format:?}: {made:?}");
            }
        }
    });
}

/// `ffmpeg` names a genre given by its number, so the others cannot be put beside it.
#[test]
fn values_that_cannot_be_joined_are_told_lost() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 2);
        let source = dir.path().join("song.mp3");
        let frames = [id3_frame("TCON", "17\0Field recording")];
        mp3_tagged_with(&ffmpeg, &sound, &frames, &source);
        let out = tempfile::tempdir().unwrap();
        let summary = made_from(&ffmpeg, &lib, &source, Format::Flac, out.path());
        assert_eq!(lost(&summary), [Loss::Tags]);
    });
}
