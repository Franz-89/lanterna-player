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
    Batch, Capabilities, Choice, Choices, Destination, Event, Format, Kind, Limits, Notice,
    Quality, Reader, Saved, Session, Start, Summary, Tools,
};
#[cfg(windows)]
use lanterna_core::convert::{Failure, Refusal};
use lanterna_core::engine::mpv::MpvLib;
use lanterna_core::speech::events::EventQueue;

mod common;

const LONGEST: Duration = Duration::from_secs(120);

fn ffmpeg() -> Option<PathBuf> {
    // `LANTERNA_TEST_FFMPEG` names another one. On Linux there is no bundled ffmpeg: use the one
    // on PATH.
    let found = if let Some(path) = std::env::var_os("LANTERNA_TEST_FFMPEG") {
        PathBuf::from(path)
    } else if cfg!(windows) {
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
        common::mpv::missing_tool("ffmpeg is missing");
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

/// Converts `files` to WAV in `dest`, and the highest share seen before the end.
fn convert(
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
        audio: Choice {
            format: Format::Wav,
            quality: Quality::High,
        },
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
fn the_bundled_ffmpeg_can_write_wav() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let caps = Capabilities::probe(&ffmpeg);
    assert_eq!(caps.formats(Kind::Audio), [Format::Wav]);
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
            // The saved format is one this build cannot write yet.
            if session.view().can_start {
                assert_eq!(session.start(), Start::Checking);
            }
            assert!(Instant::now() < deadline, "{:?}", session.view());
            let _ = woken.recv_timeout(Duration::from_millis(20));
        }
        assert_eq!(notices, [Notice::Finished { made: 1, failed: 0 }]);
        assert!(dir.path().join("song.wav").is_file());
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

/// Starts the bundled `ffmpeg` once for each file, `workers` at once, as one would by hand.
fn by_hand(ffmpeg: &Path, files: &[PathBuf], out: &Path, workers: usize) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(file) =
                    files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let mut target = out.join(file.file_name().unwrap());
                    target.set_extension("wav");
                    let mut command = Command::new(ffmpeg);
                    command
                        .args(["-nostdin", "-hide_banner", "-v", "error", "-y", "-i"])
                        .arg(file)
                        .args(["-map", "0:0", "-map_metadata", "0", "-vn", "-sn", "-dn"])
                        .args(["-c:a", "pcm_s16le", "-threads", "1", "-rf64", "auto"])
                        .args(["-f", "wav"])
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

/// `cargo test --release -p lanterna-core --test convert speed -- --ignored --nocapture`.
/// `LANTERNA_SPEED_NORMAL_PRIORITY=1` runs the loop by hand at normal priority.
#[test]
#[ignore = "a measure, not a check"]
fn speed_against_a_loop_by_hand() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let sound = dir.path().join("noise.wav");
        noise(&sound, 30);
        let first = dir.path().join("song0.mp4");
        encode(&ffmpeg, &sound, "aac", "Song", &first);
        let mut files = vec![first.clone()];
        for n in 1..100 {
            let path = dir.path().join(format!("song{n}.mp4"));
            fs::copy(&first, &path).unwrap();
            files.push(path);
        }
        let workers = Limits::of_this_computer().light;
        let (mut batch, mut hand) = (Vec::new(), Vec::new());
        for run in 0..5 {
            let out = tempfile::tempdir().unwrap();
            let start = Instant::now();
            by_hand(&ffmpeg, &files, out.path(), workers);
            hand.push(start.elapsed().as_secs_f64());
            drop(out);

            let out = tempfile::tempdir().unwrap();
            let dest = Destination::Folder(out.path().to_path_buf());
            let start = Instant::now();
            let (summary, _) = convert(&ffmpeg, &lib, cache.path(), &files, dest);
            batch.push(start.elapsed().as_secs_f64());
            assert_eq!(summary.made.len(), files.len());
            println!(
                "run {run}: by hand {:.2} s, batch {:.2} s",
                hand[run], batch[run]
            );
        }
        for times in [&mut hand, &mut batch] {
            times.sort_by(f64::total_cmp);
        }
        println!(
            "{workers} at once, medians: by hand {:.2} s, batch {:.2} s, {:+.1}%",
            hand[2],
            batch[2],
            (batch[2] / hand[2] - 1.0) * 100.0
        );
    });
}
