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

use lanterna_core::cast::{Container, Hdr};
use lanterna_core::convert::{
    Batch, Capabilities, Choice, Choices, Destination, Event, Failure, Format, Kind, Limits, Loss,
    MediaFacts, Notice, Phase, Quality, Reader, Refusal, Saved, Session, Size, Start, Summary,
    Tools,
};
use lanterna_core::engine::mpv::MpvLib;
use lanterna_core::speech::events::EventQueue;
use lanterna_core::video360::projection;

#[path = "convert/camera.rs"]
mod camera;
mod common;

use common::paths::ffmpeg;

const LONGEST: Duration = Duration::from_secs(120);

/// The log beside what a failed test prints: it has the command lines of `ffmpeg` that failed and all
/// they said, and which encoders work.
struct Printed;

impl log::Log for Printed {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        eprintln!("{}: {}", record.level(), record.args());
    }

    fn flush(&self) {}
}

/// Runs `body` with the real tools.
fn with_tools(body: impl FnOnce(PathBuf, Arc<MpvLib>) + Send + 'static) {
    let Some(ffmpeg) = ffmpeg() else { return };
    // Only the first test of the process sets it.
    if log::set_logger(&Printed).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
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
        size: Default::default(),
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
                size: Default::default(),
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
                size: Default::default(),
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
                size: Default::default(),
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
                size: Default::default(),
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
                size: Default::default(),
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
                size: Default::default(),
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

    /// Chooses once the format is offered: those of a video wait to hear about the graphics card.
    fn choose(&mut self, kind: Kind, format: Format) {
        self.until(|session| {
            let view = session.view();
            view.groups.iter().any(|g| g.kind == kind && !g.waiting)
        });
        self.session.choose(kind, format);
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
        // The folders of the files are resolved first, and the destination checked.
        self.until(|session| session.view().can_start);
        assert!(matches!(
            self.session.start(),
            Start::Checking | Start::Started
        ));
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
        panel.choose(Kind::Video, Format::Wav);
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
        panel.choose(Kind::Video, Format::M4a);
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
        panel.choose(Kind::Video, Format::Wav);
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
        panel.choose(Kind::Video, Format::Wav);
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
        // Only its sound is asked for: the picture alone would make a video.
        panel.choose(Kind::Video, Format::Wav);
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
        panel.choose(Kind::Video, Format::Mp3);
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
                panel.choose(Kind::Video, format);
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
            panel.choose(Kind::Video, format);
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
            panel.choose(Kind::Video, format);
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
            panel.choose(Kind::Video, format);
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
            panel.choose(Kind::Video, format);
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
        size: Default::default(),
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
                size: Default::default(),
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
        size: Default::default(),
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
    panel.choose(Kind::Video, choice.format);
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
                    size: Default::default(),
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
                size: Default::default(),
            };
            let mut panel = Panel::new(&ffmpeg, &lib);
            let made = sound_of(&mut panel, &file, choice, out.path());
            let (length, onset) = length_and_onset(&ffmpeg, &made);
            let what = || {
                let seen = what_is_seen(&ffmpeg, &lib, &file);
                format!("{name}: {length} s, heard at {onset}\n{seen}")
            };
            assert!((length - 11.0).abs() < 0.08, "{}", what());
            assert!((onset - 10.0).abs() < 0.06, "{}", what());
        }
    });
}

/// Of a lossless track libmpv may not say how wide its samples are, least of all beside one that
/// cannot be decoded: the new file has the bits of the track all the same.
#[test]
fn a_lossless_track_keeps_its_bits_beside_a_broken_one() {
    with_tools(|ffmpeg, lib| {
        if !offered(&ffmpeg).contains(&Format::Alac) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (sound, whole) = (dir.path().join("noise.wav"), dir.path().join("whole.m4a"));
        noise(&sound, 1);
        let mut args = vec!["-c:a", "alac", "-map", "0", "-map", "0", "-map", "0"];
        args.extend(["-sample_fmt:a:0", "s32p", "-sample_fmt:a:1", "s32p"]);
        args.extend(["-sample_fmt:a:2", "s16p"]);
        run(&ffmpeg, &sound, &args, &whole);
        let broken = dir.path().join("broken.m4a");
        let mut bytes = fs::read(&whole).unwrap();
        // The second time the name is that of the settings of the codec; the bits of a sample come
        // after the version and the length of a frame.
        let bits = (0..bytes.len() - 4)
            .filter(|&at| &bytes[at..at + 4] == b"alac")
            .nth(1)
            .unwrap()
            + 13;
        assert_eq!(bytes[bits], 24);
        bytes[bits] = 77;
        fs::write(&broken, bytes).unwrap();
        let mut reader = Reader::new(&lib).unwrap();
        for file in [&whole, &broken] {
            for (stream, depth) in [(1, 24), (2, 16)] {
                let mut panel = Panel::new(&ffmpeg, &lib);
                panel.session.add(std::slice::from_ref(file));
                panel.choose(Kind::Audio, Format::Flac);
                let open = Some((vec![file.clone()], Some(stream)));
                panel.session.set_open_file(open);
                let summary = panel.convert();
                assert_eq!(summary.failed, [], "{file:?} {stream}");
                let made = reader.media(&summary.made[0], &AtomicBool::new(false));
                assert_eq!(made.unwrap().audio[0].depth, depth, "{file:?} {stream}");
            }
        }
    });
}

/// libmpv says that a TS is longer the more of it it has read, which differs when several files are read
/// together.
#[test]
fn the_late_sound_of_every_file_of_a_batch_is_found() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("film.ts");
        late_film(&ffmpeg, &first, "aac", 10.0);
        let short = dir.path().join("short.ts");
        late_film(&ffmpeg, &short, "aac", 0.5);
        if !says_when_streams_start(&ffmpeg, &short) {
            return;
        }
        let films = dir.path().join("films");
        fs::create_dir(&films).unwrap();
        let files: Vec<(PathBuf, Kind)> = (0..40)
            .map(|n| {
                let copy = films.join(format!("{n}.ts"));
                fs::copy(&first, &copy).unwrap();
                (copy, Kind::Video)
            })
            .collect();
        let choices = Choices {
            video: Choice {
                format: Format::Wav,
                quality: Quality::High,
                size: Default::default(),
            },
            ..Choices::default()
        };
        let (cache, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let tools = (ffmpeg.as_path(), &lib);
        let summary = to_the_end(tools, cache.path(), files, choices, out.path(), LONGEST);
        assert_eq!((summary.failed.len(), summary.made.len()), (0, 40));
        // Of 16 bits, stereo, at 48 kHz.
        let seconds = |file: &PathBuf| fs::metadata(file).unwrap().len() as f64 / 192_000.0;
        let short: Vec<f64> = summary
            .made
            .iter()
            .map(seconds)
            .filter(|seconds| (seconds - 11.0).abs() > 0.08)
            .collect();
        assert!(short.is_empty(), "{} of 40: {short:?}", short.len());
    });
}

/// What `ffmpeg`, with a long look, and libmpv say of `path`: for a failure seen only in CI.
fn what_is_seen(ffmpeg: &Path, lib: &Arc<MpvLib>, path: &Path) -> String {
    let header = Command::new(ffmpeg)
        .args(["-hide_banner", "-analyzeduration", "60M"])
        .args(["-probesize", "100M", "-i"])
        .arg(path)
        .output()
        .unwrap();
    let mut reader = Reader::new(lib).unwrap();
    let facts = reader.media(path, &AtomicBool::new(false));
    let facts = facts.map(|facts| {
        let streams: Vec<i64> = facts.audio.iter().map(|track| track.ff_index).collect();
        (facts.media.duration, streams)
    });
    let header = String::from_utf8_lossy(&header.stderr);
    format!("{header}libmpv duration and streams: {facts:?}")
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
                size: Default::default(),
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
                size: Default::default(),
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
            size: Default::default(),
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

/// Converts `files` into the folder `dest`, and how the batch ends.
fn to_the_end(
    (ffmpeg, lib): (&Path, &Arc<MpvLib>),
    cache: &Path,
    files: Vec<(PathBuf, Kind)>,
    choices: Choices,
    dest: &Path,
    longest: Duration,
) -> Summary {
    let events = EventQueue::new();
    let (wake, woken) = channel();
    events.set_waker(move || {
        let _ = wake.send(());
    });
    let tools = Arc::new(Tools {
        ffmpeg: Some(ffmpeg.to_path_buf()),
        mpv: Some(Arc::clone(lib)),
        cache_dir: cache.to_path_buf(),
    });
    let dest = Destination::Folder(dest.to_path_buf());
    let _batch = Batch::start(files, choices, dest, tools, Arc::clone(&events));
    let deadline = Instant::now() + longest;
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

/// Converts `files`, videos all, to `format` in the folder `dest`.
fn videos(
    ffmpeg: &Path,
    lib: &Arc<MpvLib>,
    files: &[PathBuf],
    format: Format,
    quality: Quality,
    dest: &Path,
) -> Summary {
    let choice = Choice {
        format,
        quality,
        size: Default::default(),
    };
    videos_as(ffmpeg, lib, files, choice, dest)
}

fn videos_as(
    ffmpeg: &Path,
    lib: &Arc<MpvLib>,
    files: &[PathBuf],
    video: Choice,
    dest: &Path,
) -> Summary {
    let cache = tempfile::tempdir().unwrap();
    let choices = Choices {
        video,
        ..Choices::default()
    };
    let files = files.iter().map(|f| (f.clone(), Kind::Video)).collect();
    let tools = (ffmpeg, lib);
    to_the_end(tools, cache.path(), files, choices, dest, LONGEST)
}

/// Converts the pictures `files` as `choice` says, and how the batch ends.
fn convert_pictures(
    choice: Choice,
    tools: &(PathBuf, Arc<MpvLib>),
    cache: &Path,
    files: &[PathBuf],
    dest: &Path,
) -> Summary {
    let choices = Choices {
        picture: choice,
        ..Choices::default()
    };
    fs::create_dir_all(dest).unwrap();
    let files = files.iter().map(|f| (f.clone(), Kind::Picture)).collect();
    let longest = Duration::from_secs(900);
    to_the_end((&tools.0, &tools.1), cache, files, choices, dest, longest)
}

/// The one file `summary` made; `None`, with a line, when this computer cannot encode for `format`.
#[track_caller]
fn only_made(summary: &Summary, format: Format) -> Option<PathBuf> {
    if let [(_, Failure::Refused(Refusal::NeedsHardware | Refusal::Hdr))] = summary.failed[..] {
        eprintln!("SKIPPED: nothing here encodes for {format:?}");
        return None;
    }
    assert_eq!(summary.failed, [], "{format:?}");
    assert_eq!(summary.made.len(), 1, "{format:?}");
    Some(summary.made[0].clone())
}

/// What `ffmpeg` says of the file `path`.
fn header(ffmpeg: &Path, path: &Path) -> String {
    let said = Command::new(ffmpeg)
        .args(["-hide_banner", "-i"])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&said.stderr).into_owned()
}

/// Twelve seconds of 1280x720 with a tone, at 30 pictures a second, in `dir`.
fn long_film(ffmpeg: &Path, dir: &Path) -> PathBuf {
    let (wav, path) = (dir.join("film.wav"), dir.join("a-film.mp4"));
    noise(&wav, 12);
    let args = [
        "-filter_complex",
        "testsrc2=s=1280x720:r=30:d=12,format=yuv420p[v]",
        "-map",
        "[v]",
        "-map",
        "0:a",
        "-c:v",
        "libsvtav1",
        "-preset",
        "11",
        "-crf",
        "40",
        "-c:a",
        "aac",
    ];
    run(ffmpeg, &wav, &args, &path);
    path
}

/// The same with its sound twice, in Italian and in English, and subtitles with a style.
fn film_of_many_tracks(ffmpeg: &Path, dir: &Path) -> PathBuf {
    let ass = dir.join("styled.ass");
    let head = "[Script Info]\nScriptType: v4.00+\n\n[V4+ Styles]\n\
                Format: Name, Fontname, Fontsize, Bold\nStyle: Default,Arial,40,1\n\n[Events]\n\
                Format: Layer, Start, End, Style, Text\n\
                Dialogue: 0,0:00:00.50,0:00:03.00,Default,Uno\n\
                Dialogue: 0,0:00:04.00,0:00:06.00,Default,Due\n";
    fs::write(&ass, head).unwrap();
    let path = dir.join("many.mkv");
    let status = Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(long_film(ffmpeg, dir))
        .arg("-i")
        .arg(&ass)
        .args(["-map", "0:v", "-map", "0:a", "-map", "0:a", "-map", "1"])
        .args(["-c", "copy", "-metadata:s:a:0", "language=ita"])
        .args(["-metadata:s:a:1", "language=eng"])
        .args(["-metadata:s:s:0", "language=ita"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    path
}

/// The film as a phone held upright writes it: turned by its header.
fn upright_film(ffmpeg: &Path, dir: &Path) -> PathBuf {
    let path = dir.join("an-upright-film.mp4");
    let status = Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-display_rotation", "90", "-i"])
        .arg(long_film(ffmpeg, dir))
        .args(["-t", "2", "-c", "copy"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    path
}

const VIDEOS: [Format; 4] = [Format::Mp4, Format::Mkv, Format::Mov, Format::WebM];

/// The sample of several tracks, with a second kind of subtitles, a forced one, a font, a cover and
/// chapters.
fn dressed_video(ffmpeg: &Path, sample: &Path, dir: &Path) -> PathBuf {
    let chapters = dir.join("chapters.txt");
    fs::write(&chapters, chapter_list(&[0, 5000])).unwrap();
    let srt = dir.join("forced.srt");
    fs::write(&srt, "1\n00:00:01,000 --> 00:00:03,000\nForced\n\n").unwrap();
    let cover = jpeg(ffmpeg, dir);
    let font = dir.join("font.ttf");
    fs::write(&font, b"not really a font").unwrap();
    // Not named `.mkv`, so that High converts it into one.
    let path = dir.join("dressed.mk3d");
    let mut command = Command::new(ffmpeg);
    command
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(sample)
        .arg("-i")
        .arg(&srt)
        .args(["-f", "ffmetadata", "-i"])
        .arg(&chapters)
        .args(["-map", "0", "-map", "1", "-map_chapters", "2", "-c", "copy"])
        .args(["-metadata:s:s:1", "language=eng"])
        .args(["-disposition:s:1", "forced"])
        .args(["-metadata:s:a:1", "title=Original"])
        .arg("-attach")
        .arg(&cover)
        .args(["-attach"])
        .arg(&font)
        .args(["-metadata:s:t:0", "mimetype=image/jpeg"])
        .args([
            "-metadata:s:t:1",
            "mimetype=application/x-truetype-font",
            "-f",
            "matroska",
        ])
        .arg(&path);
    assert!(command.status().unwrap().success());
    path
}

#[test]
fn a_video_with_many_tracks_keeps_them_in_every_format() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sample = film_of_many_tracks(&ffmpeg, dir.path());
        let source = dressed_video(&ffmpeg, &sample, dir.path());
        let mut reader = Reader::new(&lib).unwrap();
        let cancel = AtomicBool::new(false);
        let before = reader.media(&source, &cancel).unwrap();
        assert_eq!((before.audio.len(), before.media.subtitles.len()), (2, 2));
        assert_eq!(before.video_facts.attachments, 1);
        let languages = |facts: &MediaFacts| -> Vec<Option<String>> {
            facts.audio.iter().map(|a| a.language.clone()).collect()
        };
        for format in VIDEOS {
            let out = dir.path().join(format.id());
            fs::create_dir(&out).unwrap();
            let summary = videos(
                &ffmpeg,
                &lib,
                std::slice::from_ref(&source),
                format,
                Quality::High,
                &out,
            );
            let Some(made) = only_made(&summary, format) else {
                continue;
            };
            let after = reader.media(&made, &cancel).unwrap();
            assert_eq!(languages(&after), languages(&before), "{format:?}");
            assert_eq!(after.media.subtitles.len(), 2, "{format:?}");
            let starts: Vec<f64> = after.chapters.iter().map(|c| c.start).collect();
            assert_eq!(starts.len(), 2, "{format:?}");
            assert!((starts[1] - 5.0).abs() < 0.2, "{format:?}: {starts:?}");
            let said = header(&ffmpeg, &made);
            assert_eq!(said.matches("(forced)").count() > 0, format != Format::Mov);
            // Every one of the four holds it, MP4 and MOV under the name of the track.
            assert!(said.contains(": Original"), "{format:?}: {said}");
            let kept = matches!(format, Format::Mkv | Format::Mp4);
            assert_eq!(after.cover.is_some(), kept, "{format:?}: {said}");
            let fonts = usize::from(format == Format::Mkv);
            assert_eq!(after.video_facts.attachments, fonts, "{format:?}: {said}");
            if format == Format::Mkv {
                assert!(said.contains("filename        : cover.jpg"), "{said}");
                assert_eq!(lost(&summary), []);
            } else {
                assert!(lost(&summary).contains(&Loss::SubtitleStyle));
            }
        }
    });
}

#[test]
fn a_video_filmed_upright_is_upright() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let source = upright_film(&ffmpeg, dir.path());
        let mut reader = Reader::new(&lib).unwrap();
        let cancel = AtomicBool::new(false);
        for (format, quality, rotation, size) in [
            // Copied, the mark of the turn stays in the header.
            (Format::Mkv, Quality::High, 270, (1280, 720)),
            (Format::Mp4, Quality::Small, 0, (720, 1280)),
        ] {
            let out = dir.path().join(quality.id());
            fs::create_dir(&out).unwrap();
            let files = std::slice::from_ref(&source);
            let summary = videos(&ffmpeg, &lib, files, format, quality, &out);
            let Some(made) = only_made(&summary, format) else {
                continue;
            };
            let after = reader.media(&made, &cancel).unwrap();
            let picture = after.media.video.unwrap();
            assert_eq!(after.video_facts.rotation, rotation, "{quality:?}");
            assert_eq!((picture.width, picture.height), size, "{quality:?}");
        }
    });
}

#[test]
fn hdr_stays_hdr_and_interlaced_and_odd_pictures_are_put_right() {
    with_tools(move |ffmpeg, lib| {
        let interlaced = fixture("interlaced.ts");
        let dir = tempfile::tempdir().unwrap();
        let mut reader = Reader::new(&lib).unwrap();
        let cancel = AtomicBool::new(false);
        let short = dir.path().join("hdr.mkv");
        let graph = "testsrc2=s=1280x720:r=24:d=1,format=yuv420p10le,setparams=range=tv\
                     :colorspace=bt2020nc:color_primaries=bt2020:color_trc=smpte2084[v]";
        let light = "mastering-display=G(0.265,0.69)B(0.15,0.06)R(0.68,0.32)WP(0.3127,0.329)\
                     L(1000,0.005):content-light=1000,400";
        let status = Command::new(&ffmpeg)
            .args(["-nostdin", "-v", "error", "-filter_complex", graph])
            .args(["-map", "[v]", "-c:v", "libsvtav1", "-preset", "11"])
            .args(["-svtav1-params", light])
            .arg(&short)
            .status()
            .unwrap();
        assert!(status.success());
        let odd = dir.path().join("odd.mkv");
        let args = [
            "-t",
            "1",
            "-an",
            "-filter:v",
            "scale=641:359:out_range=full,format=yuvj444p",
            "-c:v",
            "mjpeg",
        ];
        run(&ffmpeg, &interlaced, &args, &odd);
        for (source, size, range) in [
            (&short, (1280, 720), Hdr::Hdr10),
            (&interlaced, (256, 144), Hdr::Sdr),
            (&odd, (640, 358), Hdr::Sdr),
        ] {
            let name = source.file_stem().unwrap().to_string_lossy().into_owned();
            let out = dir.path().join(format!("out-{name}"));
            fs::create_dir(&out).unwrap();
            let files = std::slice::from_ref(source);
            let summary = videos(&ffmpeg, &lib, files, Format::Mp4, Quality::Medium, &out);
            let Some(made) = only_made(&summary, Format::Mp4) else {
                continue;
            };
            let after = reader.media(&made, &cancel).unwrap();
            assert!(!after.video_facts.interlaced, "{name}");
            let picture = after.media.video.unwrap();
            assert_eq!((picture.width, picture.height), size, "{name}");
            assert_eq!(picture.hdr, range, "{name}");
            if range == Hdr::Hdr10 {
                let said = header(&ffmpeg, &made);
                for part in ["smpte2084", "Mastering display", "Content light"] {
                    assert!(said.contains(part), "no {part}: {said}");
                }
            }
        }
    });
}

/// When the last packet of the stream `kind` (`v` or `a`) of `path` ends.
fn ends_at(ffmpeg: &Path, path: &Path, kind: &str) -> f64 {
    let map = format!("0:{kind}:0");
    let said = Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-progress", "pipe:1", "-nostats"])
        .arg("-i")
        .arg(path)
        .args(["-map", &map, "-c", "copy", "-f", "matroska", "-y"])
        .arg(if cfg!(windows) { "NUL" } else { "/dev/null" })
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&said.stdout).into_owned();
    let last = said
        .lines()
        .filter_map(|line| line.strip_prefix("out_time_us="))
        .next_back()
        .unwrap();
    last.parse::<f64>().unwrap() / 1e6
}

#[test]
fn a_variable_frame_rate_keeps_picture_and_sound_together() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sample = long_film(&ffmpeg, dir.path());
        // Two seconds of pictures that come alternately close together and far apart.
        let source = dir.path().join("phone.mkv");
        let args = [
            "-t",
            "4",
            "-filter:v",
            "scale=640:360,setpts='if(lt(N,60),N*2,120+(N-60)/2)/60/TB',format=nv12",
            "-fps_mode:v",
            "passthrough",
            "-enc_time_base:v",
            "1/600",
            "-c:v",
            "mjpeg",
            "-c:a",
            "copy",
        ];
        let flat = dir.path().join("flat.mkv");
        run(&ffmpeg, &sample, &args, &flat);
        // Filmed upright, as a phone says it.
        let mut command = Command::new(&ffmpeg);
        command
            .args(["-nostdin", "-v", "error", "-display_rotation", "90", "-i"])
            .arg(&flat)
            .args(["-c", "copy"])
            .arg(&source);
        assert!(command.status().unwrap().success());
        let before = picture_times(&ffmpeg, &source);
        let pictures = before.len();
        // Those of the four seconds asked for, however close together they come.
        assert_eq!(pictures, 300);
        let picture = ends_at(&ffmpeg, &source, "v");
        let sound = ends_at(&ffmpeg, &source, "a");
        let summary = videos(
            &ffmpeg,
            &lib,
            std::slice::from_ref(&source),
            Format::Mp4,
            Quality::Medium,
            dir.path(),
        );
        let Some(made) = only_made(&summary, Format::Mp4) else {
            return;
        };
        let after = (ends_at(&ffmpeg, &made, "v"), ends_at(&ffmpeg, &made, "a"));
        assert!((after.0 - picture).abs() < 0.05, "{after:?}, {picture}");
        assert!((after.1 - sound).abs() < 0.05, "{after:?}, {sound}");
        // None dropped and none shown twice.
        let shown = picture_times(&ffmpeg, &made);
        assert_eq!(shown.len(), pictures, "{before:?}\n{shown:?}");
        let mut reader = Reader::new(&lib).unwrap();
        let facts = reader.media(&made, &AtomicBool::new(false)).unwrap();
        let picture = facts.media.video.unwrap();
        assert_eq!((picture.width, picture.height), (360, 640));
        assert_eq!(facts.video_facts.rotation, 0);
    });
}

#[test]
fn a_copied_sphere_is_still_a_sphere() {
    with_tools(move |ffmpeg, lib| {
        let source = fixture("sphere.mp4");
        let dir = tempfile::tempdir().unwrap();
        for format in [Format::Mkv, Format::Mp4] {
            let out = dir.path().join(format.id());
            fs::create_dir(&out).unwrap();
            // The sample is an MP4 already, which High would skip.
            let copy = dir.path().join("sphere.mkv");
            let args = ["-c", "copy"];
            run(&ffmpeg, &source, &args, &copy);
            let files = std::slice::from_ref(if format == Format::Mp4 {
                &copy
            } else {
                &source
            });
            let summary = videos(&ffmpeg, &lib, files, format, Quality::High, &out);
            let made = only_made(&summary, format).unwrap();
            assert!(projection::detect(&made).is_some(), "{format:?}");
        }
    });
}

/// Dolby Vision with no other base is `dvh1` in MP4, which FFmpeg writes into no Matroska.
#[test]
fn hevc_marked_as_dolby_vision_is_copied_into_mkv() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("dolby.mp4");
        let args = ["-map", "0:v", "-c", "copy", "-tag:v", "hvc1"];
        run(&ffmpeg, &fixture("upright-bframes.mov"), &args, &source);
        let mut bytes = fs::read(&source).unwrap();
        let entries = bytes.windows(4).position(|b| b == b"stsd").unwrap();
        let tag = bytes[entries..].windows(4).position(|b| b == b"hvc1");
        let at = entries + tag.unwrap();
        bytes[at..at + 4].copy_from_slice(b"dvh1");
        fs::write(&source, bytes).unwrap();
        assert!(header(&ffmpeg, &source).contains("dvh1"));

        let out = dir.path().join("out");
        fs::create_dir(&out).unwrap();
        let files = std::slice::from_ref(&source);
        let summary = videos(&ffmpeg, &lib, files, Format::Mkv, Quality::High, &out);
        assert_eq!((&summary.failed[..], &summary.lost[..]), (&[][..], &[][..]));
        // A copy that fails is encoded again, never as HEVC for a picture of this size.
        let made = header(&ffmpeg, &summary.made[0]);
        assert!(made.contains("Video: hevc"), "{made}");
    });
}

#[test]
fn a_late_sound_stays_late_in_a_ts_that_starts_at_ten_hours() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sound = dir.path().join("sound.wav");
        noise(&sound, 4);
        let source = dir.path().join("late.ts");
        let mut command = Command::new(&ffmpeg);
        command
            .args(["-nostdin", "-v", "error", "-stream_loop", "3"])
            .arg("-i")
            .arg(fixture("gopro.mov"))
            .args(["-itsoffset", "1.5", "-t", "1", "-i"])
            .arg(&sound)
            .args(["-map", "0:v", "-map", "1:a", "-c:v", "copy", "-c:a", "aac"])
            .args(["-output_ts_offset", "36000"])
            .arg(&source);
        assert!(command.status().unwrap().success());
        for (quality, format) in [(Quality::High, Format::Mp4), (Quality::Small, Format::Mkv)] {
            let files = std::slice::from_ref(&source);
            let summary = videos(&ffmpeg, &lib, files, format, quality, dir.path());
            let Some(made) = only_made(&summary, format) else {
                continue;
            };
            let ends = (ends_at(&ffmpeg, &made, "v"), ends_at(&ffmpeg, &made, "a"));
            // The sound is heard from 1.5 s to 2.5 s; moved to the start it would end at 1.
            assert!((ends.0 - 4.0).abs() < 0.2, "{format:?}: {ends:?}");
            assert!((ends.1 - 2.5).abs() < 0.2, "{format:?}: {ends:?}");
        }
    });
}

/// A subtitle of pictures: one blue dot shown for a second.
fn picture_subtitle(path: &Path) {
    let mut sup = Vec::new();
    let mut segment = |at: u32, kind: u8, data: &[u8]| {
        sup.extend(b"PG");
        sup.extend((at * 90_000).to_be_bytes());
        sup.extend(0u32.to_be_bytes());
        sup.push(kind);
        sup.extend((data.len() as u16).to_be_bytes());
        sup.extend(data);
    };
    // The composition of a new epoch, its window, palette and object.
    let shown = [
        0, 64, 0, 48, 0x10, 0, 0, 0x80, 0, 0, 1, 0, 0, 0, 0, 0, 8, 0, 8,
    ];
    let window = [1, 0, 0, 8, 0, 8, 0, 1, 0, 1];
    segment(1, 0x16, &shown);
    segment(1, 0x17, &window);
    segment(1, 0x14, &[0, 0, 1, 41, 240, 110, 255]);
    segment(1, 0x15, &[0, 0, 0, 0xC0, 0, 0, 7, 0, 1, 0, 1, 1, 0, 0]);
    segment(1, 0x80, &[]);
    segment(2, 0x16, &[0, 64, 0, 48, 0x10, 0, 1, 0, 0, 0, 0]);
    segment(2, 0x17, &window);
    segment(2, 0x80, &[]);
    fs::write(path, sup).unwrap();
}

#[test]
fn six_sound_tracks_and_ten_subtitles_go_into_mp4() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("plain.mkv");
        film(&ffmpeg, &plain, &[0, 1, 2, 3, 4, 5], None, &[]);
        let srt = dir.path().join("a.srt");
        fs::write(&srt, "1\n00:00:00,000 --> 00:00:01,000\nWords\n\n").unwrap();
        let sup = dir.path().join("a.sup");
        picture_subtitle(&sup);
        let font = dir.path().join("font.ttf");
        fs::write(&font, b"not really a font").unwrap();
        let source = dir.path().join("many.mkv");
        let mut command = Command::new(&ffmpeg);
        command
            .args(["-nostdin", "-v", "error", "-i"])
            .arg(&plain)
            .arg("-i")
            .arg(&srt)
            .arg("-i")
            .arg(&sup)
            .args(["-map", "0"]);
        for i in 0..10 {
            command.args(["-map", if i < 7 { "1" } else { "2" }]);
        }
        command
            .args(["-c", "copy", "-attach"])
            .arg(&font)
            .args(["-metadata:s:t:0", "mimetype=application/x-truetype-font"])
            .arg(&source);
        assert!(command.status().unwrap().success());
        let mut reader = Reader::new(&lib).unwrap();
        let cancel = AtomicBool::new(false);
        let before = reader.media(&source, &cancel).unwrap();
        assert_eq!((before.audio.len(), before.media.subtitles.len()), (6, 10));
        let files = std::slice::from_ref(&source);
        let summary = videos(&ffmpeg, &lib, files, Format::Mp4, Quality::High, dir.path());
        let Some(made) = only_made(&summary, Format::Mp4) else {
            return;
        };
        let after = reader.media(&made, &cancel).unwrap();
        assert_eq!((after.audio.len(), after.media.subtitles.len()), (6, 7));
        let lost = lost(&summary);
        for loss in [Loss::PictureSubtitles, Loss::SubtitleStyle] {
            assert!(lost.contains(&loss), "{loss:?}: {lost:?}");
        }
    });
}

/// The range, matrix, primaries and transfer `ffmpeg` reads of the picture of `path`. BT.470 BG and
/// SMPTE 170M are one matrix, named by the second.
#[track_caller]
fn colours(ffmpeg: &Path, path: &Path) -> [String; 4] {
    let said = header(ffmpeg, path);
    let video = said
        .lines()
        .find(|line| line.contains("Video:"))
        .unwrap_or_else(|| panic!("{path:?}\n{said}"));
    let inside = &video[video.find("yuv").unwrap_or_else(|| panic!("{video}"))..];
    let inside = inside
        .split_once('(')
        .and_then(|(_, rest)| rest.split_once(')'))
        .unwrap_or_else(|| panic!("{video}"))
        .0;
    let mut parts = inside.split(", ");
    let range = parts.next().unwrap().to_string();
    let named = parts.next().filter(|part| *part != "progressive");
    let mut three: Vec<&str> = named.unwrap_or("unknown").split('/').collect();
    if three.len() == 1 {
        three = vec![three[0]; 3];
    }
    let matrix = if three[0] == "bt470bg" {
        "smpte170m"
    } else {
        three[0]
    };
    [range, matrix.into(), three[1].into(), three[2].into()]
}

/// The red, green and blue of the middle of the first picture of `path`, as its tags say to show it.
fn middle(ffmpeg: &Path, path: &Path, scratch: &Path) -> [u8; 3] {
    let args = [
        "-frames:v",
        "1",
        "-c:v",
        "png",
        "-pix_fmt",
        "rgb24",
        "-f",
        "image2pipe",
    ];
    run(ffmpeg, path, &args, scratch);
    let file = std::io::BufReader::new(fs::File::open(scratch).unwrap());
    let mut reader = png::Decoder::new(file).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let frame = reader.next_frame(&mut pixels).unwrap();
    let at = frame.line_size * (frame.height as usize / 2) + frame.width as usize / 2 * 3;
    [pixels[at], pixels[at + 1], pixels[at + 2]]
}

/// A video of one flat colour in `dir`, its picture tagged with `tags`: range, matrix, primaries and
/// transfer.
fn flat(
    ffmpeg: &Path,
    dir: &Path,
    name: &str,
    size: (usize, usize),
    tags: Option<[&str; 4]>,
) -> PathBuf {
    let raw = dir.join("flat.raw");
    let (width, height) = size;
    let chroma = width / 2 * height / 2;
    let rgb = name == "rgb";
    let mut picture = vec![120u8; width * height];
    picture.extend(std::iter::repeat_n(80u8, chroma));
    picture.extend(std::iter::repeat_n(190u8, chroma));
    if rgb {
        picture = [220, 90, 23].repeat(width * height);
    }
    let (pixels, codec) = if rgb {
        ("rgb24", "png")
    } else {
        ("yuv420p", "libsvtav1")
    };
    fs::write(&raw, picture.repeat(30)).unwrap();
    let path = dir.join(format!("{name}.mkv"));
    let filter = match tags {
        Some([range, matrix, primaries, trc]) => format!(
            "setparams=range={range}:colorspace={matrix}:color_primaries={primaries}:color_trc={trc}"
        ),
        None => "null".into(),
    };
    let status = Command::new(ffmpeg)
        .args([
            "-nostdin", "-v", "error", "-f", "rawvideo", "-pix_fmt", pixels,
        ])
        .args(["-s", &format!("{width}x{height}"), "-r", "25", "-i"])
        .arg(&raw)
        .args(["-vf", &filter, "-c:v", codec, "-crf", "10"])
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success(), "{name}");
    path
}

/// A source by name, size and the colours it says, and the colours its new file is to say.
type Case = (
    &'static str,
    (usize, usize),
    Option<[&'static str; 4]>,
    [&'static str; 4],
);

/// An encoded picture says its colours as its source did, or as a player takes them from the size of
/// a source that says nothing: BT.601 for a small one, else BT.709.
#[test]
fn an_encoded_picture_keeps_its_colours() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let ntsc = ["tv", "smpte170m", "smpte170m", "smpte170m"];
        let pal_full = ["pc", "bt470bg", "bt470bg", "smpte170m"];
        let hd = ["tv", "bt709", "bt709", "bt709"];
        let hd_full = ["pc", "bt709", "bt709", "bt709"];
        let cases: [Case; 12] = [
            // The gammas of DVD and broadcast.
            (
                "gamma28",
                (720, 576),
                Some(["tv", "bt470bg", "bt470bg", "bt470bg"]),
                ["tv", "bt470bg", "bt470bg", "bt470bg"],
            ),
            (
                "gamma22",
                (720, 480),
                Some(["tv", "smpte170m", "bt470m", "bt470m"]),
                ["tv", "smpte170m", "bt470m", "bt470m"],
            ),
            // Red, green and blue: the matrix of its size.
            (
                "rgb",
                (1280, 720),
                Some(["pc", "gbr", "bt709", "bt709"]),
                hd,
            ),
            ("ntsc", (720, 480), Some(ntsc), ntsc),
            ("pal", (720, 576), Some(pal_full), pal_full),
            ("hd", (1280, 720), Some(hd), hd),
            ("hdfull", (1280, 720), Some(hd_full), hd_full),
            // Its own tags, whatever its size says.
            ("old", (1280, 720), Some(ntsc), ntsc),
            ("small", (720, 480), None, ntsc),
            ("large", (1280, 720), None, hd),
            // Too wide for H.264, so HEVC.
            ("wide", (4352, 576), Some(pal_full), pal_full),
            // Names VideoToolbox does not have.
            (
                "widegamma",
                (4352, 576),
                Some(["tv", "smpte170m", "bt470m", "bt470m"]),
                ["tv", "smpte170m", "bt470m", "bt470m"],
            ),
        ];
        let files: Vec<PathBuf> = cases
            .iter()
            .map(|(name, size, tags, _)| flat(&ffmpeg, dir.path(), name, *size, *tags))
            .collect();
        let shown: Vec<[u8; 3]> = files
            .iter()
            .zip(&cases)
            .map(|(file, (_, _, tags, expected))| {
                if tags.is_some() {
                    return middle(&ffmpeg, file, &dir.path().join("in.png"));
                }
                // As the player takes it.
                let [range, matrix, ..] = expected;
                let tagged = dir.path().join("tagged.mkv");
                let filter = format!("setparams=range={range}:colorspace={matrix}");
                run(
                    &ffmpeg,
                    file,
                    &["-vf", &filter, "-c:v", "libsvtav1", "-crf", "10"],
                    &tagged,
                );
                middle(&ffmpeg, &tagged, &dir.path().join("in.png"))
            })
            .collect();

        for format in [Format::Mp4, Format::WebM] {
            let out = tempfile::tempdir().unwrap();
            let summary = videos(&ffmpeg, &lib, &files, format, Quality::Small, out.path());
            if let [(_, Failure::Refused(Refusal::NeedsHardware)), ..] = summary.failed[..] {
                eprintln!("SKIPPED: nothing here encodes for {format:?}");
                continue;
            }
            assert_eq!(summary.failed, [], "{format:?}");
            let mut wrong = Vec::new();
            for ((name, _, _, [range, matrix, primaries, trc]), before) in cases.iter().zip(&shown)
            {
                let extension = if format == Format::Mp4 { "mp4" } else { "webm" };
                let made = out.path().join(format!("{name}.{extension}"));
                let matrix = if *matrix == "bt470bg" {
                    "smpte170m"
                } else {
                    matrix
                };
                let expected = [*range, matrix, *primaries, *trc].map(str::to_string);
                // What the stream itself says, without what the container says beside it.
                let stream = if format == Format::Mp4 {
                    let bare = if header(&ffmpeg, &made).contains("Video: av1") {
                        // Made where no card encodes. TS does not hold it: MP4, told no colours.
                        let bare = dir.path().join("bare.mp4");
                        let mut args = vec!["-c", "copy", "-color_range", "unknown"];
                        for said in ["-colorspace", "-color_primaries", "-color_trc"] {
                            args.extend([said, "unknown"]);
                        }
                        run(&ffmpeg, &made, &args, &bare);
                        let bytes = fs::read(&bare).unwrap();
                        assert!(!bytes.windows(4).any(|name| name == b"colr"), "{name}");
                        bare
                    } else {
                        let bare = dir.path().join("bare.ts");
                        run(&ffmpeg, &made, &["-c", "copy", "-f", "mpegts"], &bare);
                        bare
                    };
                    colours(&ffmpeg, &bare)
                } else {
                    expected.clone()
                };
                let whole = colours(&ffmpeg, &made);
                let after = middle(&ffmpeg, &made, &dir.path().join("out.png"));
                let close = before.iter().zip(after).all(|(a, b)| a.abs_diff(b) <= 6);
                if stream != expected || whole != expected || !close {
                    wrong.push(format!(
                        "{name}: {whole:?}, stream {stream:?}, shown {after:?} for {before:?}"
                    ));
                }
            }
            assert!(wrong.is_empty(), "{format:?}\n{}", wrong.join("\n"));
        }
    });
}

/// A small file of `tests/fixtures/convert`, which is in the repository: the bundled `ffmpeg`
/// writes no AVI and no track of telemetry.
fn fixture(name: &str) -> PathBuf {
    common::paths::repo_root()
        .join("core/tests/fixtures/convert")
        .join(name)
}

/// The times of the pictures of `path`, in the order they are shown.
fn picture_times(ffmpeg: &Path, path: &Path) -> Vec<f64> {
    let said = Command::new(ffmpeg)
        .args(["-nostdin", "-hide_banner", "-i"])
        .arg(path)
        .args([
            "-map",
            "0:v:0",
            "-vf",
            "showinfo",
            "-fps_mode",
            "passthrough",
            // Not the frame rate: pictures closer together than that would stop the encoder. MJPEG stops
            // at two of one time too.
            "-enc_time_base:v",
            "demux",
        ])
        .args([
            "-c:v",
            "png",
            "-pix_fmt",
            "rgb24",
            "-f",
            "image2pipe",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(said.status.success(), "not all of {path:?} was read");
    String::from_utf8_lossy(&said.stderr)
        .lines()
        .filter_map(|line| line.split_once("pts_time:"))
        .map(|(_, rest)| rest.split_whitespace().next().unwrap().parse().unwrap())
        .collect()
}

/// H.264 and HEVC in AVI say no order of their pictures, so a copy would scramble them.
#[test]
fn the_pictures_of_an_avi_are_shown_in_order() {
    with_tools(|ffmpeg, lib| {
        let files = ["h264", "hevc", "mpeg4"].map(|name| fixture(&format!("{name}-bframes.avi")));

        for format in [Format::Mkv, Format::Mp4] {
            let out = tempfile::tempdir().unwrap();
            let summary = videos(&ffmpeg, &lib, &files, format, Quality::High, out.path());
            assert_eq!(summary.failed, [], "{format:?}");
            let mut wrong = Vec::new();
            for made in &summary.made {
                let times = picture_times(&ffmpeg, made);
                let steps = times
                    .windows(2)
                    .all(|pair| (pair[1] - pair[0] - 0.04).abs() < 0.002);
                if times.len() != 25 || !steps {
                    let first = &times[..times.len().min(12)];
                    wrong.push(format!("{made:?}: {} pictures, {first:?}", times.len()));
                }
            }
            assert_eq!(summary.made.len(), 3, "{format:?}");
            assert!(wrong.is_empty(), "{format:?}\n{}", wrong.join("\n"));
        }
    });
}

/// The data tracks of `path`, by the kinds `ffmpeg` says, sorted.
fn data_tracks(ffmpeg: &Path, path: &Path) -> Vec<String> {
    let mut kinds: Vec<String> = header(ffmpeg, path)
        .lines()
        .filter_map(|line| line.split_once("Data:"))
        .map(|(_, data)| {
            let known = ["gpmd", "tmcd", "fdsc"];
            let found = known.iter().find(|kind| data.contains(&format!("({kind}")));
            found.map_or_else(|| data.trim().to_string(), |kind| (*kind).to_string())
        })
        .collect();
    kinds.sort();
    kinds
}

/// The telemetry and the timecode of a camera go into MP4 and MOV; what no format takes is told.
#[test]
fn the_data_tracks_are_kept_or_told() {
    with_tools(|ffmpeg, lib| {
        let gopro = fixture("gopro.mov");
        // With a second kind of data, which no new file takes.
        let other = fixture("gopro-other.mov");
        assert_eq!(data_tracks(&ffmpeg, &other), ["fdsc", "gpmd", "tmcd"]);

        for format in [Format::Mp4, Format::Mov, Format::Mkv] {
            let out = tempfile::tempdir().unwrap();
            let files = [gopro.clone(), other.clone()];
            let summary = videos(&ffmpeg, &lib, &files, format, Quality::Small, out.path());
            if let [(_, Failure::Refused(Refusal::NeedsHardware)), ..] = summary.failed[..] {
                eprintln!("SKIPPED: nothing here encodes for {format:?}");
                continue;
            }
            assert_eq!(summary.failed, [], "{format:?}");
            assert_eq!(summary.made.len(), 2, "{format:?}");
            let told: Vec<&Path> = summary
                .lost
                .iter()
                .filter(|(_, loss)| *loss == Loss::Data)
                .map(|(path, _)| path.as_path())
                .collect();
            if format == Format::Mkv {
                assert_eq!(told.len(), 2, "{told:?}");
                continue;
            }
            assert_eq!(told, [other.as_path()], "{format:?}");
            for made in &summary.made {
                assert_eq!(
                    data_tracks(&ffmpeg, made),
                    ["gpmd", "tmcd"],
                    "{format:?} {made:?}"
                );
            }
        }
    });
}

/// The picture number `n` of `path`, in red, green and blue: its width, height and pixels.
fn picture(ffmpeg: &Path, path: &Path, n: usize, scratch: &Path) -> (usize, usize, Vec<u8>) {
    picture_through("null", ffmpeg, path, n, scratch)
}

/// [`picture`], after `filter`.
fn picture_through(
    filter: &str,
    ffmpeg: &Path,
    path: &Path,
    n: usize,
    scratch: &Path,
) -> (usize, usize, Vec<u8>) {
    let select = format!("select=eq(n\\,{n}),{filter}");
    let args = [
        "-vf",
        &select,
        "-frames:v",
        "1",
        "-c:v",
        "png",
        "-pix_fmt",
        "rgb24",
        "-f",
        "image2pipe",
    ];
    run(ffmpeg, path, &args, scratch);
    let file = std::io::BufReader::new(fs::File::open(scratch).unwrap());
    let mut reader = png::Decoder::new(file).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let frame = reader.next_frame(&mut pixels).unwrap();
    (frame.width as usize, frame.height as usize, pixels)
}

/// `picture` turned counter-clockwise by `degrees`, a multiple of 90.
fn turned(picture: (usize, usize, Vec<u8>), degrees: u32) -> (usize, usize, Vec<u8>) {
    (0..degrees / 90).fold(picture, |(width, height, pixels), _| {
        let mut out = Vec::with_capacity(pixels.len());
        // The last column becomes the first row.
        for x in (0..width).rev() {
            for y in 0..height {
                let at = (y * width + x) * 3;
                out.extend_from_slice(&pixels[at..at + 3]);
            }
        }
        (height, width, out)
    })
}

/// A picture that is interlaced and turned is made whole before it is turned: its fields are lines
/// only as the file holds it.
#[test]
fn an_interlaced_and_turned_picture_is_made_whole_then_turned() {
    with_tools(|ffmpeg, lib| {
        let interlaced = fixture("interlaced.ts");
        let dir = tempfile::tempdir().unwrap();
        let file = |degrees: u32| {
            let path = dir.path().join(format!("turn{degrees}.mp4"));
            let status = Command::new(&ffmpeg)
                .args(["-nostdin", "-v", "error", "-display_rotation"])
                .arg(degrees.to_string())
                .arg("-i")
                .arg(&interlaced)
                .args(["-map", "0:v:0", "-c", "copy", "-t", "2"])
                .arg(&path)
                .status()
                .unwrap();
            assert!(status.success(), "{degrees}");
            path
        };
        let turns = [0, 90, 180, 270];
        let files: Vec<PathBuf> = turns.iter().map(|&degrees| file(degrees)).collect();
        // WebM takes SVT-AV1, MKV the hardware where there is some.
        for (format, extension) in [(Format::Mkv, "mkv"), (Format::WebM, "webm")] {
            let out = tempfile::tempdir().unwrap();
            let summary = videos(&ffmpeg, &lib, &files, format, Quality::Medium, out.path());
            if let [(_, Failure::Refused(Refusal::NeedsHardware)), ..] = summary.failed[..] {
                eprintln!("SKIPPED: nothing here encodes");
                continue;
            }
            assert_eq!(summary.failed, [], "{format:?}");
            let scratch = dir.path().join("frame.png");
            let made = |degrees: u32| {
                let path = out.path().join(format!("turn{degrees}.{extension}"));
                // Of 10 bits, as one made without a card is, `ffmpeg` would mix the colour of two lines
                // where it does not of two columns, which does not turn with the picture. Of 8 bits it
                // mixes neither.
                picture_through("format=yuv420p", &ffmpeg, &path, 20, &scratch)
            };
            let upright = made(0);
            for degrees in [90, 180, 270] {
                let expected = turned(upright.clone(), degrees);
                let found = made(degrees);
                assert_eq!((found.0, found.1), (expected.0, expected.1), "{degrees}");
                let far = found
                    .2
                    .iter()
                    .zip(&expected.2)
                    .filter(|(a, b)| a.abs_diff(**b) > 48)
                    .count();
                // The two were encoded apart, which changes single values here and there.
                assert!(
                    far * 1000 < found.2.len(),
                    "{degrees}: {far} of {} values differ",
                    found.2.len()
                );
            }
        }
    });
}

/// Every picture attached to a Matroska file goes into a new one; MP4 holds one and says so.
#[test]
fn a_second_attached_picture_is_kept_or_told() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let film = long_film(&ffmpeg, dir.path());
        let cover = jpeg(&ffmpeg, dir.path());
        let back = dir.path().join("back.png");
        png_of(&back, 32, 24);
        // Not named `.mkv`, so that High converts it into one.
        let source = dir.path().join("two.mk3d");
        let status = Command::new(&ffmpeg)
            .args(["-nostdin", "-v", "error", "-i"])
            .arg(&film)
            .args(["-map", "0", "-c", "copy", "-t", "1", "-attach"])
            .arg(&cover)
            .arg("-attach")
            .arg(&back)
            .args(["-metadata:s:t:0", "mimetype=image/jpeg"])
            .args(["-metadata:s:t:1", "mimetype=image/png", "-f", "matroska"])
            .arg(&source)
            .status()
            .unwrap();
        assert!(status.success());
        let pictures = |path: &Path| {
            let said = header(&ffmpeg, path);
            let attached = said.lines().filter(|line| line.contains("(attached pic)"));
            attached
                .map(|line| if line.contains("png") { "png" } else { "jpeg" })
                .collect::<Vec<_>>()
        };
        assert_eq!(pictures(&source), ["jpeg", "png"]);

        for (format, kept, told) in [
            (Format::Mkv, &["jpeg", "png"][..], false),
            (Format::Mp4, &["jpeg"][..], true),
        ] {
            let out = tempfile::tempdir().unwrap();
            let files = [source.clone()];
            let summary = videos(&ffmpeg, &lib, &files, format, Quality::High, out.path());
            let Some(made) = only_made(&summary, format) else {
                continue;
            };
            assert_eq!(pictures(&made), kept, "{format:?}");
            let lost = summary.lost.contains(&(source.clone(), Loss::Cover));
            assert_eq!(lost, told, "{format:?}");
        }
    });
}

/// MOV has no place for the mark of a forced subtitle and says so; MP4 keeps it.
#[test]
fn a_forced_subtitle_is_kept_or_told() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let film = film_of_many_tracks(&ffmpeg, dir.path());
        let source = dir.path().join("forced.mkv");
        let args = [
            "-map",
            "0",
            "-c",
            "copy",
            "-t",
            "2",
            "-disposition:s:0",
            "forced",
        ];
        run(&ffmpeg, &film, &args, &source);

        for (format, forced) in [(Format::Mp4, true), (Format::Mov, false)] {
            let out = tempfile::tempdir().unwrap();
            let files = [source.clone()];
            let summary = videos(&ffmpeg, &lib, &files, format, Quality::Medium, out.path());
            let Some(made) = only_made(&summary, format) else {
                continue;
            };
            assert_eq!(
                header(&ffmpeg, &made).contains("(forced)"),
                forced,
                "{format:?}"
            );
            let told = summary.lost.contains(&(source.clone(), Loss::Forced));
            assert_eq!(told, !forced, "{format:?}: {:?}", summary.lost);
        }
    });
}

/// A video in `dir` of a grey picture with a red top left quarter.
fn corner(ffmpeg: &Path, dir: &Path) -> PathBuf {
    let (width, height) = (640, 360);
    // Red in the top left quarter, else grey.
    let pixels: Vec<u8> = (0..height)
        .flat_map(|y| {
            (0..width).flat_map(move |x| {
                if x < width / 2 && y < height / 2 {
                    [220, 20, 20]
                } else {
                    [128, 128, 128]
                }
            })
        })
        .collect();
    let raw = dir.join("corner.raw");
    fs::write(&raw, pixels.repeat(5)).unwrap();
    let flat = dir.join("flat.mkv");
    let status = Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-f", "rawvideo"])
        .args(["-pix_fmt", "rgb24", "-s", "640x360", "-r", "25", "-i"])
        .arg(&raw)
        .args(["-vf", "format=yuv420p", "-c:v", "libsvtav1", "-crf", "10"])
        .arg(&flat)
        .status()
        .unwrap();
    assert!(status.success());
    flat
}

/// Where the red corner of the picture of `path` is shown: the quarters of the four corners that
/// are red.
fn red_corners(ffmpeg: &Path, path: &Path, scratch: &Path) -> Vec<&'static str> {
    let (width, height, pixels) = picture(ffmpeg, path, 0, scratch);
    let red = |x: usize, y: usize| {
        let at = (y * width + x) * 3;
        pixels[at] > 150 && pixels[at + 1] < 100 && pixels[at + 2] < 100
    };
    let (left, right, top, bottom) = (width / 8, width * 7 / 8, height / 8, height * 7 / 8);
    [
        ("top left", left, top),
        ("top right", right, top),
        ("bottom left", left, bottom),
        ("bottom right", right, bottom),
    ]
    .into_iter()
    .filter(|&(_, x, y)| red(x, y))
    .map(|(name, ..)| name)
    .collect()
}

/// Every turn goes the right way, seen on the pixels.
#[test]
fn a_turned_picture_is_turned_the_right_way() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let flat = corner(&ffmpeg, dir.path());
        let turns = [
            (90, "bottom left"),
            (180, "bottom right"),
            (270, "top right"),
        ];
        let files: Vec<PathBuf> = turns
            .iter()
            .map(|(degrees, _)| {
                let path = dir.path().join(format!("turn{degrees}.mp4"));
                // Counter-clockwise, to be shown.
                let status = Command::new(&ffmpeg)
                    .args(["-nostdin", "-v", "error", "-display_rotation"])
                    .arg(degrees.to_string())
                    .arg("-i")
                    .arg(&flat)
                    .args(["-c", "copy"])
                    .arg(&path)
                    .status()
                    .unwrap();
                assert!(status.success());
                path
            })
            .collect();
        let out = tempfile::tempdir().unwrap();
        let summary = videos(
            &ffmpeg,
            &lib,
            &files,
            Format::Mp4,
            Quality::Small,
            out.path(),
        );
        if let [(_, Failure::Refused(Refusal::NeedsHardware)), ..] = summary.failed[..] {
            eprintln!("SKIPPED: nothing here encodes");
            return;
        }
        assert_eq!(summary.failed, []);
        let scratch = dir.path().join("frame.png");
        for (degrees, corner) in turns {
            let made = out.path().join(format!("turn{degrees}.mp4"));
            let found = red_corners(&ffmpeg, &made, &scratch);
            assert_eq!(found, [corner], "{degrees}");
        }
    });
}

/// HDR keeps what its frames say of their colours.
#[test]
fn an_encoded_hdr_picture_keeps_its_tags() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let tags = |trc| Some(["tv", "bt2020nc", "bt2020", trc]);
        let files = [("pq", "smpte2084"), ("hlg", "arib-std-b67")]
            .map(|(name, trc)| flat(&ffmpeg, dir.path(), name, (1280, 720), tags(trc)));
        let out = tempfile::tempdir().unwrap();
        let summary = videos(
            &ffmpeg,
            &lib,
            &files,
            Format::Mp4,
            Quality::Small,
            out.path(),
        );
        if let [
            (_, Failure::Refused(Refusal::NeedsHardware | Refusal::Hdr)),
            ..,
        ] = summary.failed[..]
        {
            eprintln!("SKIPPED: nothing here encodes HDR");
            return;
        }
        assert_eq!(summary.failed, []);
        for (name, trc) in [("pq", "smpte2084"), ("hlg", "arib-std-b67")] {
            let made = out.path().join(format!("{name}.mp4"));
            let expected = ["tv", "bt2020nc", "bt2020", trc].map(str::to_string);
            assert_eq!(colours(&ffmpeg, &made), expected, "{name}");
        }
    });
}

/// Each of the eight ways a picture can be turned and mirrored is shown as the source is, by
/// whatever encodes it: SVT-AV1, which WebM takes, refuses the pictures a vertical flip hands on.
#[test]
fn a_mirrored_picture_is_shown_as_its_source() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let flat = corner(&ffmpeg, dir.path());
        let cases: Vec<(u32, bool)> = [0, 90, 180, 270]
            .into_iter()
            .flat_map(|degrees| [(degrees, false), (degrees, true)])
            .collect();
        let files: Vec<PathBuf> = cases
            .iter()
            .map(|&(degrees, mirrored)| {
                let path = dir.path().join(format!("turn{degrees}-{mirrored}.mp4"));
                let mut command = Command::new(&ffmpeg);
                command.args(["-nostdin", "-v", "error", "-display_rotation"]);
                command.arg(degrees.to_string());
                if mirrored {
                    command.arg("-display_hflip");
                }
                command.arg("-i").arg(&flat).args(["-c", "copy"]).arg(&path);
                assert!(command.status().unwrap().success());
                path
            })
            .collect();
        let scratch = dir.path().join("frame.png");
        let shown: Vec<_> = files
            .iter()
            .map(|source| red_corners(&ffmpeg, source, &scratch))
            .collect();
        // The mirror does move the corner.
        assert_eq!(
            (&shown[0], &shown[1]),
            (&vec!["top left"], &vec!["top right"])
        );

        for (format, extension) in [(Format::Mp4, "mp4"), (Format::WebM, "webm")] {
            let out = tempfile::tempdir().unwrap();
            let summary = videos(&ffmpeg, &lib, &files, format, Quality::Small, out.path());
            if let [(_, Failure::Refused(Refusal::NeedsHardware)), ..] = summary.failed[..] {
                eprintln!("SKIPPED: nothing here encodes for {format:?}");
                continue;
            }
            assert_eq!(summary.failed, [], "{format:?}");
            for ((degrees, mirrored), shown) in cases.iter().zip(&shown) {
                let name = format!("turn{degrees}-{mirrored}.{extension}");
                let found = red_corners(&ffmpeg, &out.path().join(name), &scratch);
                assert_eq!(&found, shown, "{format:?} {degrees}, mirrored: {mirrored}");
            }
        }
    });
}

/// Sources whose tags the scaler cannot carry are encoded from their pixels as they are, and
/// refused with a reason where the pixels have to be changed.
#[test]
fn colours_the_scaler_cannot_carry_do_not_fail_the_encoder() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let cases = [
            ("bt2020c", ["tv", "bt2020c", "bt2020", "bt709"]),
            ("ictcp", ["tv", "ictcp", "bt709", "bt709"]),
            ("ycgco", ["tv", "ycgco", "bt709", "bt709"]),
            ("log100", ["tv", "bt709", "bt709", "log100"]),
        ];
        let files =
            cases.map(|(name, tags)| flat(&ffmpeg, dir.path(), name, (1280, 720), Some(tags)));
        // Ten bits would have to become eight for the card, which only the scaler does.
        let deep = dir.path().join("deep.mkv");
        let args = [
            "-vf",
            "format=yuv420p10le,setparams=colorspace=ycgco",
            "-c:v",
            "libsvtav1",
        ];
        let plain = flat(&ffmpeg, dir.path(), "plain", (1280, 720), None);
        run(&ffmpeg, &plain, &args, &deep);

        for format in [Format::Mp4, Format::WebM] {
            let out = tempfile::tempdir().unwrap();
            let summary = videos(&ffmpeg, &lib, &files, format, Quality::Small, out.path());
            if let [(_, Failure::Refused(Refusal::NeedsHardware)), ..] = summary.failed[..] {
                eprintln!("SKIPPED: nothing here encodes for {format:?}");
                continue;
            }
            assert_eq!(summary.failed, [], "{format:?}");
            assert_eq!(summary.made.len(), cases.len(), "{format:?}");
            for (name, [_, matrix, ..]) in &cases[..3] {
                let extension = if format == Format::Mp4 { "mp4" } else { "webm" };
                let made = out.path().join(format!("{name}.{extension}"));
                assert_eq!(colours(&ffmpeg, &made)[1], *matrix, "{format:?} {name}");
            }
        }
        let of_deep = |format| {
            let out = tempfile::tempdir().unwrap();
            let one = std::slice::from_ref(&deep);
            let summary = videos(&ffmpeg, &lib, one, format, Quality::Small, out.path());
            (out, summary)
        };
        // SVT-AV1 takes them as they are, with an encoder of the card or without.
        let (out, summary) = of_deep(Format::Mp4);
        assert_eq!(summary.failed, []);
        let made = colours(&ffmpeg, &out.path().join("deep.mp4"));
        assert_eq!(made[1], "ycgco");
        // MOV holds no AV1.
        let (_, summary) = of_deep(Format::Mov);
        let [(_, Failure::Refused(refusal))] = &summary.failed[..] else {
            panic!("{summary:?}");
        };
        assert!(
            matches!(refusal, Refusal::Colours | Refusal::NeedsHardware),
            "{refusal:?}"
        );
    });
}

/// What a GIF says of itself.
struct Gif {
    size: (u16, u16),
    /// Of each picture, in hundredths of a second.
    delays: Vec<u16>,
    /// How many times it is to be played again, 0 for ever.
    loops: Option<u16>,
}

impl Gif {
    fn seconds(&self) -> f64 {
        self.delays.iter().map(|&d| f64::from(d)).sum::<f64>() / 100.0
    }
}

/// Reads the blocks of the GIF `path`, passing over its pictures.
fn gif(path: &Path) -> Gif {
    let bytes = fs::read(path).unwrap();
    assert_eq!(&bytes[..6], b"GIF89a");
    let word = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let colours = |flags: u8| match flags & 0x80 {
        0 => 0,
        _ => 3 << ((flags & 7) + 1),
    };
    // Past the sub-blocks that begin at `at`.
    let past = |mut at: usize| {
        while bytes[at] != 0 {
            at += 1 + usize::from(bytes[at]);
        }
        at + 1
    };
    let mut made = Gif {
        size: (word(6), word(8)),
        delays: Vec::new(),
        loops: None,
    };
    let mut at = 13 + colours(bytes[10]);
    loop {
        match bytes[at] {
            0x21 => {
                if bytes[at + 1] == 0xf9 {
                    made.delays.push(word(at + 4));
                }
                if bytes[at + 1] == 0xff && bytes[at + 3..].starts_with(b"NETSCAPE2.0") {
                    made.loops = Some(word(at + 16));
                }
                at = past(at + 2);
            }
            0x2c => at = past(at + 11 + colours(bytes[at + 9])),
            0x3b => return made,
            other => panic!("block {other:#x}"),
        }
    }
}

/// The first picture of `path` as red, green and blue, with its width.
fn first_picture(ffmpeg: &Path, path: &Path) -> (usize, Vec<u8>) {
    let made = Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-pix_fmt", "rgb24", "-c:v", "png"])
        .args(["-f", "image2pipe", "pipe:1"])
        .output()
        .unwrap();
    assert!(made.status.success());
    let decoder = png::Decoder::new(std::io::Cursor::new(made.stdout));
    let mut reader = decoder.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgb);
    pixels.truncate(info.buffer_size());
    (info.width as usize, pixels)
}

/// Converts `source` to a GIF in `out`, which loses nothing that is told of.
fn made_gif(ffmpeg: &Path, lib: &Arc<MpvLib>, source: &Path, out: &Path) -> PathBuf {
    made_gif_losing(ffmpeg, lib, source, out, &[])
}

fn made_gif_losing(
    ffmpeg: &Path,
    lib: &Arc<MpvLib>,
    source: &Path,
    out: &Path,
    lost: &[Loss],
) -> PathBuf {
    let files = [source.to_path_buf()];
    let summary = videos(ffmpeg, lib, &files, Format::Gif, Quality::High, out);
    assert_eq!(summary.failed, []);
    let told: Vec<Loss> = summary.lost.iter().map(|(_, loss)| *loss).collect();
    assert_eq!((told.as_slice(), summary.not_smaller), (lost, 0));
    summary.made[0].clone()
}

/// A video at `path` made of `input` by `args`, encoded by the processor.
fn small_video(ffmpeg: &Path, input: &[&str], source: &Path, args: &[&str], path: &Path) {
    let mut command = Command::new(ffmpeg);
    command.args(["-nostdin", "-v", "error"]).args(input);
    command.arg("-i").arg(source).args(args);
    command.args(["-c:v", "libsvtav1", "-preset", "11", "-svtav1-params"]);
    command.args(["lp=2", "-crf", "20"]).arg(path);
    let made = command.output().unwrap();
    assert!(made.status.success(), "{made:?}");
}

#[test]
fn a_gif_of_a_video_keeps_its_length_and_loops_for_ever() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sample = long_film(&ffmpeg, dir.path());
        let source = dir.path().join("film.mp4");
        run(&ffmpeg, &sample, &["-t", "3", "-c", "copy"], &source);
        let mut reader = Reader::new(&lib).unwrap();
        let cancel = AtomicBool::new(false);
        let before = reader.media(&source, &cancel).unwrap();
        let made = gif(&made_gif(&ffmpeg, &lib, &source, dir.path()));
        assert_eq!(made.size, (480, 270));
        assert_eq!(made.loops, Some(0));
        let seconds = before.media.duration.unwrap();
        assert!(
            (made.seconds() - seconds).abs() < 0.1,
            "{} {seconds}",
            made.seconds()
        );
        // Twelve pictures a second.
        assert!(made.delays.len().abs_diff((seconds * 12.0) as usize) <= 1);
    });
}

#[test]
fn a_gif_of_a_small_video_is_not_enlarged_and_has_square_pixels() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sample = long_film(&ffmpeg, dir.path());
        for (name, filter, size) in [
            ("small", "scale=200:120,setsar=1", (200, 120)),
            // Pixels twice as wide as tall, and twice as tall as wide.
            ("wide", "scale=160:120,setsar=2", (320, 120)),
            ("tall", "scale=200:100,setsar=1/2", (100, 100)),
            ("anamorphic", "scale=720:576,setsar=64/45", (480, 270)),
        ] {
            let source = dir.path().join(format!("{name}.mkv"));
            let args = ["-t", "0.5", "-an", "-vf", filter];
            small_video(&ffmpeg, &[], &sample, &args, &source);
            let made = gif(&made_gif(&ffmpeg, &lib, &source, dir.path()));
            assert_eq!(made.size, size, "{name}");
        }
    });
}

#[test]
fn a_gif_of_an_upright_video_stays_upright() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sample = upright_film(&ffmpeg, dir.path());
        let source = dir.path().join("phone.mp4");
        run(&ffmpeg, &sample, &["-t", "1", "-c", "copy"], &source);
        let made = gif(&made_gif(&ffmpeg, &lib, &source, dir.path()));
        assert_eq!(made.size, (480, 853));
    });
}

#[test]
fn a_gif_of_a_flipped_video_is_flipped() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sample = long_film(&ffmpeg, dir.path());
        let plain = dir.path().join("plain.mp4");
        run(
            &ffmpeg,
            &sample,
            &["-t", "0.5", "-an", "-c", "copy"],
            &plain,
        );
        let flipped = dir.path().join("flipped.mp4");
        let status = Command::new(&ffmpeg)
            .args(["-nostdin", "-v", "error", "-display_vflip", "-i"])
            .arg(&plain)
            .args(["-c", "copy"])
            .arg(&flipped)
            .status()
            .unwrap();
        assert!(status.success());
        let picture = |source: &Path| {
            let out = dir
                .path()
                .join(source.file_stem().unwrap())
                .with_extension("out");
            fs::create_dir(&out).unwrap();
            first_picture(&ffmpeg, &made_gif(&ffmpeg, &lib, source, &out))
        };
        let (width, upright) = picture(&plain);
        let (_, turned) = picture(&flipped);
        let rows: Vec<&[u8]> = upright.chunks(width * 3).rev().collect();
        let apart = |other: &[u8]| {
            let total: u64 = turned
                .iter()
                .zip(other)
                .map(|(&a, &b)| u64::from(a.abs_diff(b)))
                .sum();
            total / turned.len() as u64
        };
        let (mirrored, same) = (apart(&rows.concat()), apart(&upright));
        assert!(mirrored < 8 && same > 2 * mirrored, "{mirrored} {same}");
    });
}

#[test]
fn a_slow_source_is_not_filled_up_with_doubles() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sample = long_film(&ffmpeg, dir.path());
        let source = dir.path().join("slow.mp4");
        let args = ["-t", "3", "-an", "-vf", "fps=5,scale=320:180"];
        small_video(&ffmpeg, &[], &sample, &args, &source);
        let made = gif(&made_gif(&ffmpeg, &lib, &source, dir.path()));
        assert_eq!(made.delays, [20; 15]);
    });
}

/// libmpv lists a video of one picture as an image, and what that is shows only once it is decoded
/// all the same.
#[test]
fn a_video_of_one_picture_says_its_colours() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("one.yuv");
        fs::write(&raw, patches_frame(&WIDE_PATCHES)).unwrap();
        let source = dir.path().join("one.mkv");
        let input = "-f rawvideo -pix_fmt yuv420p10le -s 1280x720 -r 12";
        let input: Vec<&str> = input.split(' ').collect();
        let tags =
            "setparams=range=tv:colorspace=bt2020nc:color_primaries=bt2020:color_trc=smpte2084";
        small_video(&ffmpeg, &input, &raw, &["-vf", tags], &source);
        let mut reader = Reader::new(&lib).unwrap();
        for _ in 0..10 {
            let facts = reader.media(&source, &AtomicBool::new(false)).unwrap();
            let video = facts.media.video.unwrap();
            assert_eq!((video.hdr, video.bit_depth), (Hdr::Hdr10, 10));
            let colour = facts.video_facts.colour;
            let said = [
                colour.range,
                colour.matrix,
                colour.primaries,
                colour.transfer,
            ];
            let expected = ["tv", "bt2020nc", "bt2020", "smpte2084"];
            assert_eq!(said, expected.map(Some));
        }
    });
}

/// The wide gamut of BT.2020 without HDR, and HD that says nothing of its colours: a GIF shows both
/// as they were meant.
#[test]
fn the_colours_of_a_gif_are_those_of_the_video() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        // Red, green, blue, a skin and a grey, within BT.709, as each of the two writes them.
        const EXPECTED: [[u8; 3]; 5] = [
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [199, 148, 122],
            [125, 125, 125],
        ];
        // The scaler gives up some of a colour at the edge of the narrower gamut.
        for (name, patches, tags, off) in [
            (
                "wide",
                WIDE_PATCHES,
                "setparams=range=tv:colorspace=bt2020nc:color_primaries=bt2020:color_trc=bt709",
                64,
            ),
            ("untagged", HD_PATCHES, "null", 8),
        ] {
            let raw = dir.path().join(format!("{name}.yuv"));
            fs::write(&raw, patches_frame(&patches)).unwrap();
            let source = dir.path().join(format!("{name}.mkv"));
            let input = [
                "-f",
                "rawvideo",
                "-pix_fmt",
                "yuv420p10le",
                "-s",
                "1280x720",
                "-r",
                "12",
            ];
            small_video(&ffmpeg, &input, &raw, &["-vf", tags], &source);
            let made = made_gif(&ffmpeg, &lib, &source, dir.path());
            let (width, pixels) = first_picture(&ffmpeg, &made);
            for (n, expected) in EXPECTED.iter().enumerate() {
                let at = (135 * width + width / 5 * n + width / 10) * 3;
                let found = &pixels[at..at + 3];
                let near = found
                    .iter()
                    .zip(expected)
                    .all(|(&a, &b)| a.abs_diff(b) <= off);
                assert!(near, "{name} {n}: {found:?} {expected:?}");
            }
        }
    });
}

/// Luma and the two chromas, of 10 bits and limited range.
const WIDE_PATCHES: [[u16; 3]; 5] = [
    [458, 384, 739],
    [801, 284, 383],
    [268, 856, 535],
    [607, 453, 567],
    [493, 512, 512],
];
const HD_PATCHES: [[u16; 3]; 5] = [
    [250, 409, 960],
    [691, 167, 105],
    [127, 960, 471],
    [602, 446, 606],
    [493, 512, 512],
];

/// A frame of 1280x720 in five upright bands.
fn patches_frame(patches: &[[u16; 3]; 5]) -> Vec<u8> {
    let mut frame = Vec::new();
    for (plane, width, height) in [(0, 1280, 720), (1, 640, 360), (2, 640, 360)] {
        for _ in 0..height {
            for x in 0..width {
                frame.extend(patches[x * 5 / width][plane].to_le_bytes());
            }
        }
    }
    frame
}

/// Writes `seconds` over the length the Matroska file `path` says of itself and of its picture.
fn says_it_lasts(path: &Path, seconds: u32) {
    let mut bytes = fs::read(path).unwrap();
    let find = |bytes: &[u8], what: &[u8]| {
        let found: Vec<usize> = (0..bytes.len() - what.len())
            .filter(|&at| bytes[at..].starts_with(what))
            .collect();
        assert!(!found.is_empty());
        found
    };
    // The duration of the segment, in milliseconds.
    let at = find(&bytes, &[0x44, 0x89, 0x88])[0] + 3;
    bytes[at..at + 8].copy_from_slice(&(f64::from(seconds) * 1000.0).to_be_bytes());
    for at in find(&bytes, b"00:01:") {
        bytes[at..at + 8].copy_from_slice(format!("00:00:{seconds:02}").as_bytes());
    }
    fs::write(path, bytes).unwrap();
}

/// A few small pictures a second, so that a minute of them is made in no time.
const SLOW: &str = "fps=2,scale=160:90";

#[test]
fn a_gif_of_a_file_that_holds_more_than_it_says_is_refused() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sample = long_film(&ffmpeg, dir.path());
        let source = dir.path().join("lies.mkv");
        let input = ["-stream_loop", "-1", "-t", "65"];
        small_video(&ffmpeg, &input, &sample, &["-an", "-vf", SLOW], &source);
        says_it_lasts(&source, 30);
        let mut reader = Reader::new(&lib).unwrap();
        let facts = reader.media(&source, &AtomicBool::new(false)).unwrap();
        assert_eq!(facts.media.duration, Some(30.0));
        let out = dir.path().join("out");
        fs::create_dir(&out).unwrap();
        let summary = videos(&ffmpeg, &lib, &[source], Format::Gif, Quality::High, &out);
        let why = Failure::Refused(Refusal::TooLongForGif);
        assert_eq!(summary.failed.len(), 1);
        assert_eq!(summary.failed[0].1, why);
        assert_eq!(files_in(&out), 0);
    });
}

#[test]
fn a_gif_is_as_long_as_the_picture_not_as_the_sound() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let sample = long_film(&ffmpeg, dir.path());
        let sound = dir.path().join("sound.wav");
        noise(&sound, 70);
        let sound = sound.to_str().unwrap();
        // One picture, and two seconds of them.
        for (name, filter, pictures) in [
            ("one", "trim=end_frame=1,scale=160:90", 1),
            ("two", "fps=12,scale=160:90,trim=end=2", 24),
        ] {
            for container in ["mp4", "mkv"] {
                let source = dir.path().join(format!("{name}-{container}.{container}"));
                let args = ["-map", "1:v", "-map", "0:a", "-c:a", "aac", "-vf", filter];
                let mut command = Command::new(&ffmpeg);
                command
                    .args(["-nostdin", "-v", "error", "-i", sound, "-i"])
                    .arg(&sample);
                command
                    .args(args)
                    .args(["-c:v", "libsvtav1", "-preset", "11"])
                    .arg(&source);
                assert!(command.status().unwrap().success());
                let out = dir.path().join(format!("{name}-{container}"));
                fs::create_dir(&out).unwrap();
                let made = gif(&made_gif(&ffmpeg, &lib, &source, &out));
                assert_eq!(made.delays.len(), pictures, "{name} {container}");
            }
        }
    });
}

#[test]
fn a_gif_of_a_tiny_video_keeps_an_odd_height() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let raw = dir.path().join("tiny.yuv");
        fs::write(&raw, [128; 3 * (9 + 4 + 4)]).unwrap();
        let source = dir.path().join("tiny.mkv");
        let status = Command::new(&ffmpeg)
            .args([
                "-nostdin", "-v", "error", "-f", "rawvideo", "-pix_fmt", "yuv420p",
            ])
            .args(["-s", "3x3", "-r", "12", "-i"])
            .arg(&raw)
            .args(["-c:v", "png"])
            .arg(&source)
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(
            gif(&made_gif(&ffmpeg, &lib, &source, dir.path())).size,
            (3, 3)
        );
    });
}

/// The signal of each patch of an HDR picture: greys of 18, 50, 203 and 1000 nits, then 100 nits of
/// each primary of BT.2020.
fn hdr_patches(hlg: bool) -> Vec<[f64; 3]> {
    let pq = |nits: f64| {
        let p = (nits / 10_000.0).powf(0.159_301_757_812_5);
        ((0.835_937_5 + 18.851_562_5 * p) / (1.0 + 18.687_5 * p)).powf(78.843_75)
    };
    // Of a screen of 1000 nits, for the luminance `all` of the patch.
    let signal = |nits: f64, all: f64| match hlg {
        false => pq(nits),
        true => {
            let light = match nits > 0.0 {
                true => nits / (1000.0 * (all / 1000.0).powf(0.2 / 1.2)),
                false => 0.0,
            };
            match light <= 1.0 / 12.0 {
                true => (3.0 * light).sqrt(),
                false => 0.178_832_77 * (12.0 * light - 0.284_668_92).ln() + 0.559_910_73,
            }
        }
    };
    let grey = |nits| [signal(nits, nits); 3];
    vec![
        grey(18.0),
        grey(50.0),
        grey(203.0),
        grey(1000.0),
        [signal(100.0, 26.27), 0.0, 0.0],
        [0.0, signal(100.0, 67.8), 0.0],
        [0.0, 0.0, signal(100.0, 5.93)],
    ]
}

/// A video of BT.2020 and 10 bits whose picture is those patches side by side.
fn hdr_video(ffmpeg: &Path, path: &Path, hlg: bool) {
    const SIDE: usize = 64;
    let patches = hdr_patches(hlg);
    let mut planes: [Vec<u8>; 3] = Default::default();
    let (width, height) = (patches.len() * SIDE, SIDE);
    for (plane, out) in planes.iter_mut().enumerate() {
        let shrunk = if plane == 0 { 1 } else { 2 };
        for _ in 0..height / shrunk {
            for [r, g, b] in &patches {
                let y = 0.2627 * r + 0.678 * g + 0.0593 * b;
                let value = match plane {
                    0 => 64.0 + 876.0 * y,
                    1 => 512.0 + 896.0 * (b - y) / 1.8814,
                    _ => 512.0 + 896.0 * (r - y) / 1.4746,
                };
                let bytes = (value.round() as u16).to_le_bytes();
                out.extend(std::iter::repeat_n(bytes, SIDE / shrunk).flatten());
            }
        }
    }
    let raw = path.with_extension("yuv");
    fs::write(&raw, planes.concat().repeat(12)).unwrap();
    let trc = if hlg { "arib-std-b67" } else { "smpte2084" };
    let tags =
        format!("setparams=range=tv:colorspace=bt2020nc:color_primaries=bt2020:color_trc={trc}");
    let status = Command::new(ffmpeg)
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "yuv420p10le",
        ])
        .args(["-s", &format!("{width}x{height}"), "-r", "12", "-i"])
        .arg(&raw)
        .args([
            "-vf",
            &tags,
            "-c:v",
            "libsvtav1",
            "-preset",
            "8",
            "-crf",
            "4",
        ])
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn the_colours_of_a_gif_of_an_hdr_video_are_brought_to_normal_ones() {
    with_tools(move |ffmpeg, lib| {
        for hlg in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let source = dir.path().join("hdr.mkv");
            hdr_video(&ffmpeg, &source, hlg);
            // Nothing says how bright it was mastered, which libmpv gives as the most PQ reaches.
            let mut reader = Reader::new(&lib).unwrap();
            let facts = reader.media(&source, &AtomicBool::new(false)).unwrap();
            let peak = if hlg { 1000 } else { 10_000 };
            assert_eq!(facts.video_facts.peak_nits, Some(peak));
            let lost = [Loss::Hdr];
            let out = made_gif_losing(&ffmpeg, &lib, &source, dir.path(), &lost);
            let (width, pixels) = first_picture(&ffmpeg, &out);
            let row = pixels.len() / width / 3 / 2;
            let seen: Vec<[u8; 3]> = (0..7)
                .map(|patch| {
                    let at = (row * width + patch * 64 + 32) * 3;
                    [pixels[at], pixels[at + 1], pixels[at + 2]]
                })
                .collect();
            for (patch, code) in [71u8, 113, 211, 255].into_iter().enumerate() {
                let grey = seen[patch];
                assert!(
                    grey.iter().all(|&v| v.abs_diff(code) <= 6),
                    "hlg {hlg}: {seen:?}"
                );
            }
            for (patch, channel) in [(4, 0), (5, 1), (6, 2)] {
                let colour = seen[patch];
                let others = (0..3).filter(|&c| c != channel);
                for other in others {
                    assert!(colour[other] + 80 < colour[channel], "hlg {hlg}: {seen:?}");
                }
            }
        }
    });
}

/// A file whose streams go as they are is not "without loss" when the new format cannot hold all of
/// it.
#[test]
fn a_copy_that_loses_something_is_not_counted_without_loss() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/convert");
        let gopro = fixtures.join("gopro.mov");
        let plain = dir.path().join("plain.mkv");
        let streams = ["-map", "0:v", "-map", "0:a?", "-c", "copy"];
        run(&ffmpeg, &gopro, &streams, &plain);
        let ass = dir.path().join("a.ass");
        let text = "[Script Info]\nScriptType: v4.00+\n\n[Events]\nFormat: Layer, Start, End, Style, \
            Text\nDialogue: 0,0:00:00.00,0:00:01.00,Default,Words\n";
        fs::write(&ass, text).unwrap();
        let styled = dir.path().join("styled.mkv");
        let mut command = Command::new(&ffmpeg);
        command.args(["-nostdin", "-v", "error", "-i"]).arg(&plain);
        command.arg("-i").arg(&ass);
        command.args(["-map", "0", "-map", "1", "-c", "copy"]);
        assert!(command.arg(&styled).status().unwrap().success());
        let picture = dir.path().join("cover.png");
        png_of(&picture, 64, 48);
        let covered = dir.path().join("covered.mkv");
        let mut command = Command::new(&ffmpeg);
        command.args(["-nostdin", "-v", "error", "-i"]).arg(&plain);
        command.args(["-map", "0", "-c", "copy", "-attach"]);
        command.arg(&picture);
        command.args(["-metadata:s:t", "mimetype=image/png"]);
        command.args(["-metadata:s:t", "filename=cover.png"]);
        assert!(command.arg(&covered).status().unwrap().success());

        for (file, format, loss) in [
            (&plain, Format::Mp4, None),
            (&styled, Format::Mp4, Some(Loss::SubtitleStyle)),
            (&covered, Format::Mov, Some(Loss::Cover)),
            (
                &fixtures.join("gopro-other.mov"),
                Format::Mkv,
                Some(Loss::Data),
            ),
        ] {
            let mut panel = Panel::new(&ffmpeg, &lib);
            panel.session.add(std::slice::from_ref(file));
            panel.choose(Kind::Video, format);
            panel.until(|session| {
                let view = session.view();
                view.groups[0].copied > 0 || !view.warnings.is_empty()
            });
            let view = panel.session.view();
            let lost: Vec<Loss> = view.warnings.iter().map(|w| w.loss).collect();
            let copied = usize::from(loss.is_none());
            assert_eq!(view.groups[0].copied, copied, "{file:?}: {lost:?}");
            assert_eq!(lost, Vec::from_iter(loss), "{file:?}");
        }
    });
}

/// A file named as a video may hold only sound: the video formats take that sound, and a GIF, which
/// is of the picture alone, says what is missing.
#[test]
fn a_video_file_with_only_sound_goes_into_video_formats_but_not_gif() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("tone.wav");
        tones(&wav, 1);

        // Named mono, as AAC takes no layout of one speaker off the middle.
        let mut bytes = fs::read(&wav).unwrap();
        bytes[40..44].copy_from_slice(&4u32.to_le_bytes());
        fs::write(&wav, bytes).unwrap();
        let sources =
            [("a.mp4", "aac"), ("b.mkv", "aac"), ("c.webm", "libopus")].map(|(name, codec)| {
                let source = dir.path().join(name);
                run(&ffmpeg, &wav, &["-c:a", codec], &source);
                source
            });
        for format in [
            Format::Mp4,
            Format::Mkv,
            Format::Mov,
            Format::WebM,
            Format::Gif,
        ] {
            let out = dir.path().join(format.id());
            fs::create_dir(&out).unwrap();
            // Small, so that a file of the format already is made again too.
            let summary = videos(&ffmpeg, &lib, &sources, format, Quality::Small, &out);
            if format == Format::Gif {
                let why: Vec<_> = summary.failed.iter().map(|(_, f)| f.clone()).collect();
                let refused = Failure::Refused(Refusal::NoVideo);
                assert_eq!(why, vec![refused; 3]);
                assert_eq!(files_in(&out), 0);
            } else {
                assert_eq!(summary.failed, [], "{format:?}");
                assert_eq!(summary.made.len(), 3, "{format:?}");
                for made in &summary.made {
                    let mut reader = Reader::new(&lib).unwrap();
                    let facts = reader.media(made, &AtomicBool::new(false)).unwrap();
                    assert!(facts.media.video.is_none(), "{made:?}");
                    assert_eq!(facts.media.audio.len(), 1, "{made:?}");
                }
            }
        }
    });
}

/// How many values of `found` are far from those of `expected`, of a thousand, both of one size.
fn far_apart(found: &(usize, usize, Vec<u8>), expected: &(usize, usize, Vec<u8>)) -> usize {
    assert_eq!((found.0, found.1), (expected.0, expected.1));
    let pairs = found.2.iter().zip(&expected.2);
    pairs.filter(|(a, b)| a.abs_diff(**b) > 48).count() * 1000 / found.2.len()
}

/// A moving picture of three seconds with one key picture, in AV1 with sound of `codec`.
fn moving(ffmpeg: &Path, dir: &Path, codec: &str) -> PathBuf {
    let wav = dir.join("tone.wav");
    noise(&wav, 3);
    let path = dir.join(format!("moving-{codec}.mp4"));
    let args = [
        "-filter_complex",
        "testsrc2=s=320x240:r=25:d=3,format=yuv420p[v]",
        "-map",
        "[v]",
        "-map",
        "0:a",
        "-c:v",
        "libsvtav1",
        "-crf",
        "30",
        "-g",
        "75",
        "-c:a",
        codec,
    ];
    run(ffmpeg, &wav, &args, &path);
    path
}

/// A clip cut on a phone keeps what was cut out, and says by its edit list what it shows. Only MP4 and
/// MOV have one, so the others are made of what is shown alone.
#[test]
fn what_was_cut_out_of_a_clip_does_not_come_back() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let scratch = dir.path().join("frame.png");
        let upright = fixture("upright-bframes.mov");
        let moving = [("aac", Format::Mkv), ("libopus", Format::WebM)]
            .map(|(codec, format)| (moving(&ffmpeg, dir.path(), codec), format));
        let mut wrong = Vec::new();
        for (whole, format) in [
            (&upright, Format::Mkv),
            (&moving[0].0, moving[0].1),
            (&moving[1].0, moving[1].1),
        ] {
            let name = whole.file_stem().unwrap().to_string_lossy().into_owned();
            let extension = whole.extension().unwrap().to_string_lossy().into_owned();
            let start = dir.path().join(format!("{name}-start.{extension}"));
            let status = Command::new(&ffmpeg)
                .args(["-nostdin", "-v", "error", "-ss", "1.2", "-i"])
                .arg(whole)
                .args(["-c", "copy"])
                .arg(&start)
                .status()
                .unwrap();
            assert!(status.success(), "{name}");
            // Cut at the end as a phone does it: only the list is another.
            let end = dir.path().join(format!("{name}-end.{extension}"));
            let mut bytes = fs::read(whole).unwrap();
            let lists: Vec<usize> = (0..bytes.len() - 16)
                .filter(|&at| &bytes[at..at + 4] == b"elst")
                .collect();
            assert_eq!(lists.len(), 2, "{name}");
            for at in lists {
                let length = &mut bytes[at + 12..at + 16];
                let half = u32::from_be_bytes((&*length).try_into().unwrap()) / 2;
                length.copy_from_slice(&half.to_be_bytes());
            }
            fs::write(&end, bytes).unwrap();

            for (source, copied) in [(whole, true), (&start, false), (&end, false)] {
                let files = std::slice::from_ref(source);
                let out = tempfile::tempdir().unwrap();
                let summary = videos(&ffmpeg, &lib, files, format, Quality::High, out.path());
                let Some(made) = only_made(&summary, format) else {
                    continue;
                };
                let what = format!("{:?} to {format:?}", source.file_name().unwrap());
                assert_eq!(lost(&summary), [], "{what}");
                let (before, after) = (
                    picture_times(&ffmpeg, source),
                    picture_times(&ffmpeg, &made),
                );
                if before.len() != after.len() {
                    wrong.push(format!(
                        "{what}: {} pictures of {}",
                        after.len(),
                        before.len()
                    ));
                    continue;
                }
                let first = picture(&ffmpeg, &made, 0, &scratch);
                let far = far_apart(&first, &picture(&ffmpeg, source, 0, &scratch));
                let sound = (
                    length_and_onset(&ffmpeg, source).0,
                    length_and_onset(&ffmpeg, &made).0,
                );
                if far > 20 || (sound.0 - sound.1).abs() > 0.1 {
                    wrong.push(format!("{what}: {far} far, sound of {sound:?}"));
                }
                // One that is whole goes as it is, so not a pixel changes.
                if copied {
                    let shown = picture(&ffmpeg, source, 40, &scratch);
                    assert!(picture(&ffmpeg, &made, 40, &scratch) == shown, "{what}");
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}

/// The boxes of `bytes` one after the other: the kind of each, and all of it.
fn boxes(bytes: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + 8 <= bytes.len() {
        let size = number(bytes, at) as usize;
        found.push((
            bytes[at + 4..at + 8].try_into().unwrap(),
            &bytes[at..at + size],
        ));
        at += size;
    }
    found
}

fn number(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let size = (body.len() as u32 + 8).to_be_bytes();
    [&size[..], kind, body].concat()
}

/// The MP4 or MOV file `whole` with other edit lists in its tracks, as an editor writes them that keeps
/// what it cuts: it shows only `parts`, a start and a length in seconds each. The header of `whole` is at
/// its end, so that no sample moves.
fn showing(whole: &Path, parts: &[(f64, f64)], path: &Path) {
    let inner = |bytes: &[u8], kind: &[u8; 4]| {
        let found = boxes(&bytes[8..]).into_iter().find(|b| &b.0 == kind);
        found.map(|b| b.1.to_vec())
    };
    let bytes = fs::read(whole).unwrap();
    let mut out = Vec::new();
    for (kind, all) in boxes(&bytes) {
        if &kind != b"moov" {
            out.extend(all);
            continue;
        }
        let scale = number(&inner(all, b"mvhd").unwrap(), 20);
        let seconds: f64 = parts.iter().map(|part| part.1).sum();
        let length = ((seconds * f64::from(scale)) as u32).to_be_bytes();
        let mut moov = Vec::new();
        for (kind, all) in boxes(&all[8..]) {
            let mut all = all.to_vec();
            if &kind == b"mvhd" {
                all[24..28].copy_from_slice(&length);
            }
            if &kind == b"trak" {
                let clock = inner(&inner(&all, b"mdia").unwrap(), b"mdhd").unwrap();
                let ticks = f64::from(number(&clock, 20));
                // What the only part of the whole one starts with is for the decoder.
                let elst = inner(&inner(&all, b"edts").unwrap(), b"elst").unwrap();
                let first = f64::from(number(&elst, elst.len() - 8));
                let mut list = [0u32.to_be_bytes(), (parts.len() as u32).to_be_bytes()].concat();
                for (start, seconds) in parts {
                    let length = (seconds * f64::from(scale)) as u32;
                    let row = [length, (first + start * ticks) as u32, 0x1_0000];
                    list.extend(row.iter().flat_map(|n| n.to_be_bytes()));
                }
                let edts = boxed(b"edts", &boxed(b"elst", &list));
                let mut trak = Vec::new();
                for (kind, all) in boxes(&all[8..]) {
                    match &kind {
                        b"tkhd" => trak.extend([&all[..28], &length, &all[32..], &edts].concat()),
                        b"edts" => {}
                        _ => trak.extend(all),
                    }
                }
                all = boxed(b"trak", &trak);
            }
            moov.extend(all);
        }
        out.extend(boxed(b"moov", &moov));
    }
    fs::write(path, out).unwrap();
}

/// A clip of which several parts are shown, with something cut out between them or not: no copy says
/// that, in any format, as it brings back what a decoder is given before each part.
#[test]
fn a_clip_of_several_parts_is_as_long_as_they_are() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let six = [0.2, 0.68, 1.16, 1.64, 2.12, 2.6].map(|start| (start, 0.2));
        // Written again with their headers at the end, and sound of the rate it is measured by.
        let av1 = moving(&ffmpeg, dir.path(), "aac");
        let wholes =
            [("hevc", fixture("upright-bframes.mov")), ("av1", av1)].map(|(name, file)| {
                let whole = dir.path().join(name).with_extension("mp4");
                let args = ["-c:v", "copy", "-c:a", "aac", "-ar", "48000"];
                run(&ffmpeg, &file, &args, &whole);
                whole
            });
        let mut wrong = Vec::new();
        for whole in &wholes {
            for (name, parts, pictures) in [
                ("middle", &[(0.0, 1.0), (2.0, 1.0)][..], 50),
                ("touching", &[(0.0, 1.0), (1.0, 1.0)], 50),
                ("six", &six, 30),
            ] {
                let stem = whole.file_stem().unwrap().to_string_lossy();
                let source = dir.path().join(format!("{stem}-{name}.mov"));
                showing(whole, parts, &source);
                let files = std::slice::from_ref(&source);
                for format in [Format::Mkv, Format::Mp4, Format::M4a] {
                    let out = tempfile::tempdir().unwrap();
                    let summary = videos(&ffmpeg, &lib, files, format, Quality::High, out.path());
                    let Some(made) = only_made(&summary, format) else {
                        continue;
                    };
                    let seconds = f64::from(pictures) / 25.0;
                    let sound = length_and_onset(&ffmpeg, &made).0;
                    if (sound - seconds).abs() > 0.06 {
                        wrong.push(format!(
                            "{stem} {name} to {format:?}: {sound} s of {seconds}"
                        ));
                    }
                    if format == Format::M4a {
                        continue;
                    }
                    let times = picture_times(&ffmpeg, &made);
                    // `ffmpeg` gives pictures around a joint in a source with B-frames times up to three
                    // pictures late: none goes back, and none is lost.
                    let even = times
                        .windows(2)
                        .all(|t| (-0.001..0.17).contains(&(t[1] - t[0])));
                    let ends = (times[times.len() - 1] - times[0] + 0.04 - seconds).abs() < 0.13;
                    if times.len() != pictures as usize || !even || !ends {
                        wrong.push(format!(
                            "{stem} {name} to {format:?}: {} pictures of {pictures}: {times:?}",
                            times.len()
                        ));
                    }
                }
            }
        }
        // A file of sound alone has such a list too.
        let (sound, source) = (dir.path().join("sound.mp4"), dir.path().join("spoken.mp4"));
        run(&ffmpeg, &wholes[1], &["-vn", "-c", "copy"], &sound);
        showing(&sound, &[(0.0, 1.0), (2.0, 1.0)], &source);
        let files = std::slice::from_ref(&source);
        let out = tempfile::tempdir().unwrap();
        let summary = videos(&ffmpeg, &lib, files, Format::Mkv, Quality::High, out.path());
        let seconds = length_and_onset(&ffmpeg, &summary.made[0]).0;
        if (seconds - 2.0).abs() > 0.06 {
            wrong.push(format!("sound alone: {seconds} s of 2"));
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}

#[test]
fn the_sound_of_a_clip_is_that_of_its_parts_from_a_track_that_can_be_read() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let [whole, source] = ["whole.mp4", "clip.mov"].map(|name| dir.path().join(name));
        let args = [
            "-map", "0:v", "-map", "0:a", "-map", "0:a", "-c:v", "copy", "-c:a", "aac", "-ar",
            "48000",
        ];
        run(&ffmpeg, &moving(&ffmpeg, dir.path(), "aac"), &args, &whole);
        // The first sound track, the default one, becomes AC-4 by its name.
        let mut bytes = fs::read(&whole).unwrap();
        for (old, new) in [(b"mp4a", b"ac-4"), (b"esds", b"free")] {
            let header = bytes.windows(4).rposition(|w| w == b"moov").unwrap();
            let at = bytes[header..].windows(4).position(|w| w == old).unwrap();
            bytes[header + at..][..4].copy_from_slice(new);
        }
        fs::write(&whole, bytes).unwrap();
        showing(&whole, &[(0.0, 1.0), (2.0, 1.0)], &source);
        for format in [
            Format::M4a,
            Format::Mp3,
            Format::Flac,
            Format::Wav,
            Format::Aiff,
        ] {
            let out = tempfile::tempdir().unwrap();
            let files = std::slice::from_ref(&source);
            let summary = videos(&ffmpeg, &lib, files, format, Quality::High, out.path());
            assert_eq!(summary.failed, [], "{format:?}");
            let seconds = length_and_onset(&ffmpeg, &summary.made[0]).0;
            assert!((seconds - 2.0).abs() < 0.06, "{format:?}: {seconds} s");
        }
    });
}

/// Lines of subtitles in another encoding are dropped by `ffmpeg`, which ends well all the same.
#[test]
fn subtitle_lines_that_are_not_utf8_are_told() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let film = fixture("webvtt.webm");
        let source = |name: &str, lines: &[&[u8]]| {
            let srt = dir.path().join("lines.srt");
            let mut text = Vec::new();
            for (n, line) in lines.iter().enumerate() {
                let time = format!("{}\n00:00:00,{n}00 --> 00:00:00,{n}90\n", n + 1);
                text.extend([time.as_bytes(), line, b"\n\n"].concat());
            }
            fs::write(&srt, text).unwrap();
            let path = dir.path().join(name);
            let status = Command::new(&ffmpeg)
                .args(["-nostdin", "-v", "error", "-i"])
                .arg(&film)
                .arg("-i")
                .arg(&srt)
                .args(["-map", "0:v", "-map", "1", "-c", "copy"])
                .arg(&path)
                .status()
                .unwrap();
            assert!(status.success());
            path
        };
        // Windows-1252, with two lines that are the same in UTF-8.
        let western: [&[u8]; 4] = [b"one", b"caff\xe8", b"perch\xe9", b"four"];
        let files = [
            source("western.mkv", &western),
            source("utf8.mkv", &["caff\u{e8}".as_bytes(), b"two"]),
        ];
        for (format, told) in [
            (Format::Mp4, true),
            (Format::WebM, true),
            (Format::Mkv, false),
        ] {
            let out = tempfile::tempdir().unwrap();
            let quality = Quality::High;
            // A file of the asked format would be skipped.
            let files = files.clone().map(|file| match format {
                Format::Mkv => {
                    let other = file.with_extension("mk3d");
                    fs::copy(&file, &other).unwrap();
                    other
                }
                _ => file,
            });
            let summary = videos(&ffmpeg, &lib, &files, format, quality, out.path());
            assert_eq!(summary.failed, [], "{format:?}");
            assert_eq!(summary.made.len(), 2, "{format:?}");
            let expected = told.then(|| (files[0].clone(), Loss::Subtitles));
            assert_eq!(summary.lost, Vec::from_iter(expected), "{format:?}");
        }
    });
}

/// SVT-AV1 takes no more than 240 pictures a second, whatever the file has or claims.
#[test]
fn a_video_of_any_rate_goes_into_webm() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let made = |rate: u32, name: &str| {
            let path = dir.path().join(name);
            let graph = format!("testsrc2=s=160x120:r={rate}:d=1[v]");
            let args = ["-map", "[v]", "-c:v", "mjpeg", "-f", "matroska"];
            let status = Command::new(&ffmpeg)
                .args(["-nostdin", "-v", "error", "-filter_complex", &graph])
                .args(args)
                .arg(&path)
                .status()
                .unwrap();
            assert!(status.success());
            path
        };
        // `rate` pictures a second at times of a clock of `ticks`, each up to one tick late.
        let shaken = |rate: u32, ticks: u32| {
            let path = dir.path().join(format!("shaken-{rate}.mov"));
            let graph = format!(
                "testsrc2=s=160x120:r={rate}:d=1,settb=1/{ticks},\
                 setpts=floor(N*{ticks}/{rate})+mod(N*N*7\\,2)*gt({ticks}/{rate}\\,2)[v]"
            );
            let status = Command::new(&ffmpeg)
                .args(["-nostdin", "-v", "error", "-filter_complex", &graph])
                .args(["-map", "[v]", "-c:v", "mjpeg", "-fps_mode", "passthrough"])
                .args(["-enc_time_base", &format!("1:{ticks}")])
                .args(["-video_track_timescale", &ticks.to_string()])
                .arg(&path)
                .status()
                .unwrap();
            assert!(status.success());
            path
        };
        let slow = made(30, "slow.mkv");
        let [claims, slowing, slows] =
            ["claims.mkv", "slowing.mkv", "slows.mkv"].map(|name| dir.path().join(name));
        run(&ffmpeg, &slow, &["-c", "copy", "-r:v", "1000"], &claims);
        // 200 pictures in the first second, then ten in each of eleven.
        let graph = "testsrc2=s=160x120:r=200:d=12,select=lt(t\\,1)+not(mod(n\\,20))[v]";
        let status = Command::new(&ffmpeg)
            .args(["-nostdin", "-v", "error", "-filter_complex", graph])
            .args(["-map", "[v]", "-c:v", "mjpeg", "-fps_mode", "passthrough"])
            .arg(&slowing)
            .status()
            .unwrap();
        assert!(status.success());
        run(&ffmpeg, &slowing, &["-c", "copy", "-r:v", "1000"], &slows);
        let mut wrong = Vec::new();
        for (source, pictures) in [
            (made(480, "480.mkv"), 480),
            (claims, 30),
            (slows, 310),
            // Its rate is told nowhere, and `ffmpeg` takes it for 90,000.
            (fixture("uneven.ts"), 30),
            // Even on the whole, and not from one picture to the next.
            (shaken(144, 1000), 144),
            (shaken(108, 600), 108),
            (shaken(200, 600), 200),
            (shaken(240, 600), 240),
            (slow, 30),
        ] {
            let files = std::slice::from_ref(&source);
            let out = tempfile::tempdir().unwrap();
            let summary = videos(
                &ffmpeg,
                &lib,
                files,
                Format::WebM,
                Quality::High,
                out.path(),
            );
            let name = source.file_name().unwrap().to_owned();
            if !summary.failed.is_empty() {
                wrong.push(format!("{name:?}: {:?}", summary.failed));
                continue;
            }
            let made = &summary.made[0];
            let (before, after) = (
                picture_times(&ffmpeg, &source),
                picture_times(&ffmpeg, made),
            );
            assert_eq!(
                (before.len(), after.len()),
                (pictures, pictures),
                "{name:?}"
            );
            let length = |times: &[f64]| times[times.len() - 1] - times[0];
            let apart = (length(&before) - length(&after)).abs();
            assert!(apart < 0.003, "{name:?}: {apart} s");
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}

/// A Matroska file that claims a thousand pictures a second may say how many it has in all.
#[test]
fn the_pictures_of_a_whole_file_are_taken_for_its_rate_when_it_says_them() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        // 200 pictures in the first second, then ten in each of eleven.
        let slowing = dir.path().join("slowing.mkv");
        let graph = "testsrc2=s=160x120:r=200:d=12,select=lt(t\\,1)+not(mod(n\\,20))[v]";
        let status = Command::new(&ffmpeg)
            .args(["-nostdin", "-v", "error", "-filter_complex", graph])
            .args(["-map", "[v]", "-c:v", "mjpeg", "-fps_mode", "passthrough"])
            .arg(&slowing)
            .status()
            .unwrap();
        assert!(status.success());
        let mut reader = Reader::new(&lib).unwrap();
        let mut rate = |said: &[&str]| {
            let source = dir.path().join("claims.mkv");
            let args = [&["-c", "copy", "-r:v", "1000"], said].concat();
            run(&ffmpeg, &slowing, &args, &source);
            let facts = reader.media(&source, &AtomicBool::new(false)).unwrap();
            assert!(facts.media.video.unwrap().fps.unwrap() > 240.0);
            facts.video_facts.counted_fps.unwrap()
        };
        let frames = ["-metadata:s:v", "NUMBER_OF_FRAMES=310", "-metadata:s:v"];
        let counted = rate(&[]);
        assert!((28..31).contains(&counted), "{counted}");
        let said = rate(&[&frames[..], &["NUMBER_OF_BYTES=5000"]].concat());
        assert!((25..28).contains(&said), "{said}");
        // Of the film this was cut from: more bytes than there are here.
        let stale = [&frames[..], &["NUMBER_OF_BYTES=5000000000"]].concat();
        assert_eq!(rate(&stale), counted);
    });
}

/// A recording may turn from progressive to interlaced, as television does between a film and a match.
#[test]
fn a_recording_that_turns_interlaced_shows_no_combs() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let scratch = dir.path().join("frame.png");
        // A tall bar that moves: 9 pictures of 25 a second, then 10 made of 50 fields.
        let source = fixture("turns-interlaced.ts");
        let combs = |path: &Path| -> Vec<usize> {
            let args = [
                "-fps_mode",
                "passthrough",
                "-c:v",
                "png",
                "-pix_fmt",
                "rgb24",
            ];
            run(
                &ffmpeg,
                path,
                &[&args[..], &["-f", "image2pipe"]].concat(),
                &scratch,
            );
            let all = fs::read(&scratch).unwrap();
            let starts = (0..all.len()).filter(|&at| all[at..].starts_with(b"\x89PNG\r\n\x1a\n"));
            starts
                .map(|at| {
                    let file = std::io::Cursor::new(&all[at..]);
                    let mut reader = png::Decoder::new(file).read_info().unwrap();
                    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
                    let row = reader.next_frame(&mut pixels).unwrap().width as usize * 3;
                    // The bar is as high as the picture, so each row is the one above it.
                    (row..pixels.len())
                        .filter(|&at| pixels[at].abs_diff(pixels[at - row]) > 100)
                        .count()
                })
                .collect()
        };
        let before = combs(&source);
        assert!(before[..9].iter().all(|&n| n < 200), "{before:?}");
        assert!(before[10..18].iter().all(|&n| n > 2000), "{before:?}");
        for (format, quality) in [
            (Format::WebM, Quality::High),
            (Format::Mp4, Quality::Medium),
            (Format::Gif, Quality::High),
        ] {
            let out = tempfile::tempdir().unwrap();
            let files = std::slice::from_ref(&source);
            let summary = videos(&ffmpeg, &lib, files, format, quality, out.path());
            let Some(made) = only_made(&summary, format) else {
                continue;
            };
            let after = combs(&made);
            assert!(format == Format::Gif || after.len() == before.len());
            // The bar jumps a little within a row where the two halves meet.
            assert!(after.iter().all(|&n| n < 400), "{format:?}: {after:?}");
        }
    });
}

/// Matroska names its codecs itself, and mpv has no name for one it does not know.
#[test]
fn a_track_of_a_codec_nobody_knows_is_left_out() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let film = long_film(&ffmpeg, dir.path());
        let two = dir.path().join("two.mkv");
        let args = ["-t", "2", "-map", "0:v", "-map", "0:a", "-map", "0:a"];
        run(&ffmpeg, &film, &[&args[..], &["-c", "copy"]].concat(), &two);
        let bytes = fs::read(&two).unwrap();
        let names: Vec<usize> = (0..bytes.len() - 5)
            .filter(|&at| &bytes[at..at + 5] == b"A_AAC")
            .collect();
        assert_eq!(names.len(), 2);
        let mut wrong = Vec::new();
        for (track, name) in [(0, b"A_XYZ"), (1, b"A_AC4")] {
            let mut bytes = bytes.clone();
            bytes[names[track]..names[track] + 5].copy_from_slice(name);
            // Not named `.mkv`, so that High makes a new one.
            let source = dir.path().join(format!("unknown{track}.mk3d"));
            fs::write(&source, bytes).unwrap();
            let files = std::slice::from_ref(&source);
            for format in [
                Format::Mp4,
                Format::Mkv,
                Format::WebM,
                Format::Mp3,
                Format::M4a,
            ] {
                let out = tempfile::tempdir().unwrap();
                let summary = videos(&ffmpeg, &lib, files, format, Quality::High, out.path());
                if !summary.failed.is_empty() {
                    wrong.push(format!("{track} to {format:?}: {:?}", summary.failed));
                    continue;
                }
                let made = &summary.made[0];
                let said = header(&ffmpeg, made);
                assert_eq!(said.matches("Audio: ").count(), 1, "{format:?}: {said}");
                assert!((length_and_onset(&ffmpeg, made).0 - 2.0).abs() < 0.1);
                if VIDEOS.contains(&format) {
                    assert_eq!(lost(&summary), [Loss::SoundTracks], "{format:?}");
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}

/// A phone writes its spatial sound twice, in AAC and in a format of its own that `ffmpeg` cannot
/// decode, as television does with AC-4.
#[test]
fn a_sound_track_nothing_decodes_is_left_out_and_told() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let first = moving(&ffmpeg, dir.path(), "aac");
        let mut wrong = Vec::new();
        // Of two tracks the second becomes AC-4 by its name; then the only one.
        for (tracks, name) in [(2, "two.mp4"), (1, "one.mp4")] {
            let source = dir.path().join(name);
            let maps = ["-map", "0:v", "-map", "0:a", "-map", "0:a", "-c", "copy"];
            let args = match tracks {
                2 => &maps[..],
                _ => &["-c", "copy"],
            };
            run(&ffmpeg, &first, args, &source);
            let mut bytes = fs::read(&source).unwrap();
            for (old, new) in [(b"mp4a", b"ac-4"), (b"esds", b"free")] {
                let at = (0..bytes.len() - 4).rfind(|&at| &bytes[at..at + 4] == old);
                let at = at.unwrap();
                bytes[at..at + 4].copy_from_slice(new);
            }
            fs::write(&source, bytes).unwrap();
            for (format, quality) in [
                (Format::Mkv, Quality::High),
                (Format::WebM, Quality::High),
                (Format::Mov, Quality::Medium),
                (Format::Mp4, Quality::Medium),
            ] {
                let out = tempfile::tempdir().unwrap();
                let files = std::slice::from_ref(&source);
                let summary = videos(&ffmpeg, &lib, files, format, quality, out.path());
                let what = format!("{name} to {format:?}");
                if tracks == 1 {
                    match &summary.failed[..] {
                        [
                            (_, Failure::Refused(Refusal::Unreadable(_) | Refusal::NeedsHardware)),
                        ] => {}
                        other => wrong.push(format!("{what}: {other:?}")),
                    }
                    continue;
                }
                if !matches!(
                    summary.failed[..],
                    [] | [(_, Failure::Refused(Refusal::NeedsHardware))]
                ) {
                    wrong.push(format!("{what}: {:?}", summary.failed));
                    continue;
                }
                let Some(made) = only_made(&summary, format) else {
                    continue;
                };
                assert_eq!(lost(&summary), [Loss::SoundTracks], "{what}");
                assert_eq!(
                    header(&ffmpeg, &made).matches("Audio:").count(),
                    1,
                    "{what}"
                );
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}

/// The header of a clip in H.263 says no size where mpv looks for it; its pictures do.
#[test]
fn a_clip_whose_header_says_no_size_is_converted() {
    with_tools(|ffmpeg, lib| {
        let source = fixture("h263.3gp");
        for format in [Format::WebM, Format::Mp4, Format::Gif] {
            let out = tempfile::tempdir().unwrap();
            let files = std::slice::from_ref(&source);
            let summary = videos(&ffmpeg, &lib, files, format, Quality::High, out.path());
            let Some(made) = only_made(&summary, format) else {
                continue;
            };
            assert!(header(&ffmpeg, &made).contains("176x144"), "{format:?}");
        }
    });
}

/// No format here keeps the transparency of a picture that is encoded again.
#[test]
fn a_picture_that_is_no_longer_see_through_is_told() {
    with_tools(|ffmpeg, lib| {
        for (name, copied) in [
            ("alpha-prores.mov", Format::Mkv),
            ("alpha-qtrle.mov", Format::Mkv),
            ("alpha-vp9.webm", Format::Mkv),
        ] {
            let source = fixture(name);
            for (format, quality) in [
                (copied, Quality::High),
                (Format::WebM, Quality::Medium),
                (Format::Gif, Quality::High),
            ] {
                let out = tempfile::tempdir().unwrap();
                let files = std::slice::from_ref(&source);
                let summary = videos(&ffmpeg, &lib, files, format, quality, out.path());
                only_made(&summary, format);
                let told: &[Loss] = match (format, quality) {
                    (Format::Mkv, Quality::High) => &[],
                    _ => &[Loss::Alpha],
                };
                assert_eq!(lost(&summary), told, "{name} to {format:?}");
            }
        }
    });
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
                    size: Default::default(),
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
                size: Default::default(),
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
            size: Default::default(),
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
                    size: Default::default(),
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
/// format of `PEAK_FORMAT`, at the size of `PEAK_SIZE` (an id as saved in the settings) when set.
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
            size: std::env::var("PEAK_SIZE")
                .ok()
                .and_then(|id| Size::from_id(&id))
                .unwrap_or_default(),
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
                size: Default::default(),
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

/// The names in the folder `dir`, in order.
fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// A GIF is made of the clip by the plan of videos and read as a picture when it is the source, and
/// SVT-AV1 writes the AVIF and the WebM of one batch.
#[test]
fn a_song_a_photo_an_animation_and_a_clip_go_through_one_batch() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let of = |name: &str| dir.path().join(name);
        noise(&of("song.wav"), 2);
        photo(320, 240, false).save(of("photo.png")).unwrap();
        let film = long_film(&ffmpeg, dir.path());
        let filter = "fps=10,scale=160:90,split[a][b];[a]palettegen[p];[b][p]paletteuse";
        let args = ["-vf", filter, "-frames:v", "20"];
        run(&ffmpeg, &film, &args, &of("animation.gif"));
        let args = ["-t", "2", "-c", "copy"];
        run(&ffmpeg, &film, &args, &of("clip.mp4"));
        let files = [
            ("clip.mp4", Kind::Video),
            ("animation.gif", Kind::Picture),
            ("photo.png", Kind::Picture),
            ("song.wav", Kind::Audio),
        ];
        let choice = |format| Choice {
            format,
            quality: Quality::High,
            size: Default::default(),
        };
        let batch = |audio, picture, video| {
            let out = tempfile::tempdir().unwrap();
            let choices = Choices {
                audio: choice(audio),
                picture: choice(picture),
                video: choice(video),
            };
            let files = files.map(|(name, kind)| (of(name), kind)).to_vec();
            let tools = (ffmpeg.as_path(), &lib);
            let summary = to_the_end(tools, dir.path(), files, choices, out.path(), LONGEST);
            assert_eq!(summary.failed, []);
            assert_eq!(summary.made.len(), 4, "{summary:?}");
            (summary, out)
        };

        let (summary, out) = batch(Format::Flac, Format::WebP, Format::Gif);
        let made = ["animation.webp", "clip.gif", "photo.webp", "song.flac"];
        assert_eq!(names_in(out.path()), made);
        assert_eq!(lost(&summary), []);
        for name in ["animation.webp", "photo.webp"] {
            let bytes = fs::read(out.path().join(name)).unwrap();
            assert!(starts_as(Format::WebP, &bytes), "{name}");
        }
        // Old builds of `ffmpeg` do not read an animated WebP.
        if cfg!(windows) {
            let animation = out.path().join("animation.webp");
            assert_eq!(frames_of(&ffmpeg, &animation, 160), 20);
        }
        assert!(frames_of(&ffmpeg, &out.path().join("clip.gif"), 480) > 20);
        assert!(header(&ffmpeg, &out.path().join("song.flac")).contains("Audio: flac"));

        let (summary, out) = batch(Format::Mp3, Format::Avif, Format::WebM);
        let made = ["animation.avif", "clip.webm", "photo.avif", "song.mp3"];
        assert_eq!(names_in(out.path()), made);
        // An AVIF holds one picture.
        assert_eq!(summary.lost, [(of("animation.gif"), Loss::Animation)]);
        for name in ["animation.avif", "photo.avif"] {
            let bytes = fs::read(out.path().join(name)).unwrap();
            assert!(starts_as(Format::Avif, &bytes), "{name}");
        }
        let clip = header(&ffmpeg, &out.path().join("clip.webm"));
        assert!(clip.contains("Video: av1"), "{clip}");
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

/// Five pictures of 640 x 360 in an MP4, `before` the input and `after` it given to `ffmpeg`.
fn clip_of_pictures(ffmpeg: &Path, path: &Path, before: &[&str], after: &[&str]) {
    let scratch = tempfile::tempdir().unwrap();
    let frame = scratch.path().join("frame.png");
    png_of(&frame, 640, 360);
    let frames = scratch.path().join("frames");
    fs::write(&frames, fs::read(&frame).unwrap().repeat(5)).unwrap();
    let still = scratch.path().join("still.mp4");
    let made = Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-f", "image2pipe"])
        .args(["-framerate", "10", "-i"])
        .arg(&frames)
        .args(["-c:v", "mjpeg"])
        .args(after)
        .arg(&still)
        .status()
        .unwrap();
    assert!(made.success(), "{path:?}");
    let made = Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error"])
        .args(before)
        .arg("-i")
        .arg(&still)
        .args(["-c", "copy"])
        .arg(path)
        .status()
        .unwrap();
    assert!(made.success(), "{path:?}");
}

#[test]
fn a_video_is_made_as_small_as_asked() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let turn: &[&str] = &["-display_rotation", "90"];
        let wide: &[&str] = &["-aspect", "32:9"];
        // The sizes as the new file holds them, and the width of its pixels.
        let cases = [
            ("flat", &[][..], &[][..], (320, 180), None),
            ("turned", turn, &[][..], (180, 320), None),
            // Pixels twice as wide as tall: seen as 1280 x 360.
            ("wide", &[][..], wide, (160, 90), Some(20_000)),
        ];
        let choice = Choice {
            format: Format::Mp4,
            quality: Quality::High,
            size: Size::Custom(320),
        };
        let mut reader = Reader::new(&lib).unwrap();
        for (name, before, after, size, aspect) in cases {
            let source = dir.path().join(format!("{name}.mp4"));
            clip_of_pictures(&ffmpeg, &source, before, after);
            let out = dir.path().join(name);
            fs::create_dir(&out).unwrap();
            let files = std::slice::from_ref(&source);
            let summary = videos_as(&ffmpeg, &lib, files, choice, &out);
            let Some(made) = only_made(&summary, Format::Mp4) else {
                return;
            };
            let facts = reader.media(&made, &AtomicBool::new(false)).unwrap();
            let picture = facts.media.video.unwrap();
            assert_eq!((picture.width, picture.height), size, "{name}");
            assert_eq!(facts.video_facts.pixel_aspect, aspect, "{name}");
        }
    });
}

/// The filters see a turned picture upright, so the piece the small picture of a sphere is laid over
/// has its sides the other way round from those the file holds. `sphere-wide.mp4` is three pictures
/// of 640 x 320 marked as a sphere.
#[test]
fn a_turned_sphere_made_smaller_is_the_whole_picture_and_still_a_sphere() {
    with_tools(move |ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("turned.mp4");
        let made = Command::new(&ffmpeg)
            .args(["-nostdin", "-v", "error", "-display_rotation", "90", "-i"])
            .arg(fixture("sphere-wide.mp4"))
            .args(["-c", "copy", "-strict", "unofficial"])
            .arg(&source)
            .status()
            .unwrap();
        assert!(made.success());
        assert!(projection::detect(&source).is_some());
        let choice = Choice {
            format: Format::Mp4,
            quality: Quality::High,
            size: Size::Custom(320),
        };
        let files = std::slice::from_ref(&source);
        let summary = videos_as(&ffmpeg, &lib, files, choice, dir.path());
        let Some(made) = only_made(&summary, Format::Mp4) else {
            return;
        };
        assert!(projection::detect(&made).is_some());
        let plain = dir.path().join("plain.mkv");
        run(
            &ffmpeg,
            &source,
            &["-vf", "scale=160:320", "-c:v", "png"],
            &plain,
        );
        let (width, shown) = first_picture(&ffmpeg, &made);
        let (plain_width, expected) = first_picture(&ffmpeg, &plain);
        assert_eq!(
            (width, plain_width, shown.len()),
            (160, 160, expected.len())
        );
        // Both are encoded and scaled a little differently; a piece of the large picture in the
        // place of the small one is far off.
        let off: u64 = shown
            .iter()
            .zip(&expected)
            .map(|(&a, &b)| u64::from(a.abs_diff(b)))
            .sum();
        let off = off / shown.len() as u64;
        assert!(off < 12, "{off}");
    });
}
