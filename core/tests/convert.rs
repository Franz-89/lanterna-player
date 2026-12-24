//! Conversion with the real libmpv and `ffmpeg` (skipped when one of them is missing).

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use lanterna_core::cast::Container;
use lanterna_core::convert::{
    Batch, Capabilities, Choice, Choices, Destination, Event, Failure, Format, Kind, Limits, Loss,
    Quality, Reader, Refusal, Summary, Tools,
};
use lanterna_core::engine::mpv::MpvLib;
use lanterna_core::speech::events::EventQueue;

mod common;

const LONGEST: Duration = Duration::from_secs(120);

fn ffmpeg() -> Option<PathBuf> {
    // On Linux there is no bundled ffmpeg: use the one on PATH.
    let found = if cfg!(windows) {
        common::paths::repo_root().join("vendor/libmpv/ffmpeg.exe")
    } else if cfg!(target_os = "macos") {
        common::paths::repo_root().join("vendor/libmpv/ffmpeg")
    } else {
        std::env::var_os("PATH")
            .and_then(|p| {
                std::env::split_paths(&p)
                    .map(|d| d.join("ffmpeg"))
                    .find(|c| c.is_file())
            })
            .unwrap_or_default()
    };
    if !found.is_file() {
        eprintln!("SKIPPED: ffmpeg is missing");
        return None;
    }
    Some(found)
}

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

/// A PCM WAV file of two seconds of noise. With a `mask` of speakers it says where each channel
/// goes.
fn wave(path: &Path, rate: u32, channels: u16, bits: u16, mask: Option<u32>) {
    let block = channels * bits / 8;
    let mut format = Vec::new();
    format.extend(if mask.is_some() { 0xFFFE_u16 } else { 1 }.to_le_bytes());
    format.extend(channels.to_le_bytes());
    format.extend(rate.to_le_bytes());
    format.extend((rate * u32::from(block)).to_le_bytes());
    format.extend(block.to_le_bytes());
    format.extend(bits.to_le_bytes());
    if let Some(mask) = mask {
        format.extend(22u16.to_le_bytes());
        format.extend(bits.to_le_bytes());
        format.extend(mask.to_le_bytes());
        // The GUID of integer PCM.
        format.extend([1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113]);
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
        let sample = (state.cast_signed() >> 4).to_le_bytes();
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
            eprintln!("SKIPPED: this ffmpeg cannot write {format:?}");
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
        // Rate, channels, bits and, for 5.1 with its speakers at the sides as films have it, the
        // mask.
        let sounds = [
            ("song", 44_100, 2, 16, None),
            ("memo", 8_000, 1, 16, None),
            ("surround", 48_000, 6, 16, None),
            ("sides", 48_000, 6, 16, Some(0x60F)),
            ("studio", 192_000, 2, 24, None),
        ];
        let sources = sounds.map(|(name, rate, channels, bits, mask)| {
            let wav = dir.path().join(format!("{name}.wav"));
            wave(&wav, rate, channels, bits, mask);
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
                let (name, rate, channels, bits, _) = sound;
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
                    assert_eq!(u16::from(facts.audio[0].depth), bits, "{what}");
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
        let mut cases = vec![(Format::M4a, fixtures.join("loudfirst.aac"))];
        cases.push((Format::Wav, pcm));
        for (format, encoder) in [
            (Format::Opus, "libopus"),
            (Format::Ogg, "libvorbis"),
            (Format::Mp3, "libmp3lame"),
            (Format::Flac, "flac"),
        ] {
            if !offered(&ffmpeg).contains(&format) {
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
        let chapters = reader.media(&book, &cancel).unwrap().chapters;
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
            let kept = reader.media(&summary.made[0], &cancel).unwrap().chapters;
            let lost = summary.lost.contains(&(book.clone(), Loss::Chapters));
            let has_them = !matches!(format, Format::Flac | Format::Ogg | Format::Wav);
            assert_eq!(kept, if has_them { chapters } else { 0 }, "{format:?}");
            assert_eq!(lost, !has_them, "{format:?}");
        }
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
