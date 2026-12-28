//! End to end: the worker with a real `whisper-server`, a real model and ffmpeg, without a window.
//! Ignored by default; run with `cargo test e2e -- --ignored --nocapture` and
//!
//! - `LANTERNA_WHISPER_SERVER`: the `whisper-server` program; leave it unset (and have no
//!   `whisper-server` on `PATH`) to check the published engine instead: the app downloads it for
//!   this processor, checks its size and SHA-256 against the catalog and unpacks it, and the run uses it
//!   (a kept `LANTERNA_SPEECH_MODELS_DIR` that already holds the engine reuses it, with no download);
//! - `LANTERNA_SPEECH_SAMPLE`: a media file with speech in it, at least a minute long (so that
//!   it takes more than one chunk);
//! - `LANTERNA_SPEECH_MODEL` (optional): a ggml `small-q5_1` model file to use; without it the
//!   model is downloaded (the test answers "yes" to the question), into
//!   `LANTERNA_SPEECH_MODELS_DIR` if that is set (kept between runs), else into a temporary folder.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};

use lanterna_core::speech::ModelChoice;
use lanterna_core::speech::catalog::WhisperModel;

use super::platform::{Handle, LinuxPlatform};
use super::{Dirs, Events, Part, Phase, SpeechEvent};
use lanterna_core::speech::coord::Feed;
use lanterna_core::speech::run::Outcome;
use lanterna_core::speech::worker;

fn env_path(name: &str) -> PathBuf {
    std::env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("{name} is not set"))
}

/// The duration of a media file, from `ffprobe` beside `ffmpeg`.
fn duration_of(ffmpeg: &Path, media: &Path) -> f64 {
    let out = Command::new(ffmpeg.with_file_name("ffprobe"))
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(media)
        .output()
        .expect("ffprobe runs");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .expect("a duration")
}

/// Children of this process whose command line mentions `needle`.
fn children_running(needle: &str) -> Vec<u32> {
    let me = std::process::id().to_string();
    let mut found = Vec::new();
    for entry in std::fs::read_dir("/proc").unwrap().flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        // "pid (comm) state ppid ...": the command may hold spaces, so count from the last ')'.
        let after = stat.rsplit_once(')').map_or("", |(_, rest)| rest);
        let ppid = after.split_whitespace().nth(1).unwrap_or("");
        let cmdline = std::fs::read(entry.path().join("cmdline")).unwrap_or_default();
        let zombie = after.split_whitespace().next() == Some("Z");
        if ppid == me && !zombie && String::from_utf8_lossy(&cmdline).contains(needle) {
            found.push(pid);
        }
    }
    found
}

struct Harness {
    handle: Handle,
    events: Arc<Events>,
    session: u64,
    seen: Vec<SpeechEvent>,
}

impl Harness {
    fn start(session: u64, dirs: &Dirs, media: &Path, language: Option<&str>) -> Harness {
        let ffmpeg = crate::cast::find_ffmpeg().expect("ffmpeg is installed");
        let handle = Handle::new();
        let events = Events::new();
        let feed = Arc::new(Feed::default());
        let config = worker::Config {
            session,
            media: media.to_path_buf(),
            duration: duration_of(&ffmpeg, media),
            audio_index: 0,
            ffmpeg,
            dirs: dirs.clone(),
            choice: ModelChoice::Fast,
            turbo_rtf: None,
            language: language.map(str::to_string),
            max_line: None,
            variant: None,
            position: Arc::new(AtomicU64::new(0f64.to_bits())),
            handle: handle.clone(),
            caller: lanterna_core::subtitles::caller(true),
            feed_run: feed.started(),
            feed,
        };
        worker::spawn(LinuxPlatform::new(Arc::clone(&events)), config).expect("the thread starts");
        Harness {
            handle,
            events,
            session,
            seen: Vec::new(),
        }
    }

    /// Reads events (answering the download question with yes) until `done` is true for them all,
    /// or `limit` passes.
    fn wait(&mut self, limit: Duration, done: impl Fn(&[SpeechEvent]) -> bool) {
        let until = Instant::now() + limit;
        while Instant::now() < until && !done(&self.seen) {
            for event in self.events.take() {
                if let SpeechEvent::Ask { question, .. } = &event {
                    eprintln!("question: {}", question.text.replace('\n', " | "));
                    question.answer(true);
                }
                self.seen.push(event);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn finished(seen: &[SpeechEvent]) -> Option<Outcome> {
        seen.iter().find_map(|e| match e {
            SpeechEvent::Finished { outcome, .. } => Some(*outcome),
            _ => None,
        })
    }

    fn tracks(&self) -> usize {
        self.seen
            .iter()
            .filter(|e| matches!(e, SpeechEvent::Track { session, .. } if *session == self.session))
            .count()
    }

    fn percent(&self) -> u8 {
        self.seen
            .iter()
            .filter_map(|e| {
                if let SpeechEvent::Progress { percent, .. } = e {
                    Some(*percent)
                } else {
                    None
                }
            })
            .next_back()
            .unwrap_or(0)
    }
}

#[test]
#[ignore = "needs a sample and a model or a download: see the module documentation"]
fn generates_cues_ahead_and_a_cancelled_run_stops_promptly() {
    let sample = env_path("LANTERNA_SPEECH_SAMPLE");
    let engine_from_env = std::env::var_os(lanterna_core::speech::runtime::ENV_SERVER).is_some();
    let work = tempfile::tempdir().unwrap();
    let models = std::env::var_os("LANTERNA_SPEECH_MODELS_DIR")
        .map_or_else(|| work.path().join("models"), PathBuf::from);
    let dirs = Dirs {
        models: models.clone(),
        subtitles: work.path().join("subtitles"),
        data: work.path().join("data"),
    };
    if let Some(model) = std::env::var_os("LANTERNA_SPEECH_MODEL").map(PathBuf::from) {
        let target = WhisperModel::Small.component().main_file(&models);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        if !target.exists() {
            std::os::unix::fs::symlink(&model, &target).unwrap();
        }
    }

    // An engine left in a kept models folder by an earlier run is reused, not downloaded again.
    let engine_installed_before = lanterna_core::speech::catalog::whisper_runtime()
        .is_some_and(|engine| engine.installed(&models));

    // Run 1: the whole file.
    let began = Instant::now();
    let mut run = Harness::start(1, &dirs, &sample, None);
    run.wait(Duration::from_secs(1800), |seen| {
        Harness::finished(seen).is_some()
    });
    let outcome = Harness::finished(&run.seen);
    eprintln!(
        "run 1: {outcome:?} in {:.1} s, {} track events, {}%",
        began.elapsed().as_secs_f64(),
        run.tracks(),
        run.percent()
    );
    assert_eq!(outcome, Some(Outcome::Complete), "{:?}", run.seen);
    assert_eq!(run.percent(), 100);
    assert!(run.tracks() >= 1, "the track was announced");
    let downloaded = run.seen.iter().any(|e| {
        matches!(
            e,
            SpeechEvent::Phase {
                phase: Phase::Downloading(Part::Model),
                ..
            }
        )
    });
    eprintln!("the model was downloaded: {downloaded}");
    let engine_downloaded = run.seen.iter().any(|e| {
        matches!(
            e,
            SpeechEvent::Phase {
                phase: Phase::Downloading(Part::Engine),
                ..
            }
        )
    });
    eprintln!("the engine was downloaded: {engine_downloaded}");
    if !engine_from_env && !engine_installed_before {
        assert!(
            engine_downloaded,
            "no engine was found, so the pinned one must have been downloaded"
        );
    }
    let srt = run
        .seen
        .iter()
        .rev()
        .find_map(|e| {
            if let SpeechEvent::Track { srt, .. } = e {
                Some(srt.clone())
            } else {
                None
            }
        })
        .unwrap();
    let cues = lanterna_core::speech::srt::parse(&std::fs::read_to_string(&srt).unwrap());
    eprintln!("{} cues, first: {:?}", cues.len(), cues.first());
    assert!(
        !cues.is_empty()
            && cues
                .iter()
                .all(|c| !c.text.trim().is_empty() && c.end > c.start)
    );
    assert!(
        children_running("whisper-server").is_empty(),
        "the server stopped with the run"
    );

    // Run 2: another entry (a fixed language), stopped after its first chunk.
    let mut run = Harness::start(2, &dirs, &sample, Some("en"));
    run.wait(Duration::from_secs(900), |seen| {
        seen.iter().any(|e| matches!(e, SpeechEvent::Track { .. }))
    });
    assert!(
        run.tracks() >= 1,
        "the first chunk was recognized: {:?}",
        run.seen
    );
    assert!(
        !children_running("whisper-server").is_empty(),
        "the server is up while the run works"
    );
    let stopped_at = Instant::now();
    run.handle.cancel();
    run.wait(Duration::from_secs(10), |seen| {
        Harness::finished(seen).is_some()
    });
    let took = stopped_at.elapsed();
    eprintln!(
        "run 2: cancelled, finished event after {:.2} s",
        took.as_secs_f64()
    );
    assert_eq!(Harness::finished(&run.seen), Some(Outcome::Cancelled));
    assert!(took < Duration::from_secs(3), "{took:?}");
    assert!(!run.handle.slot.is_running());
    let gone = Instant::now() + Duration::from_secs(3);
    while !children_running("whisper-server").is_empty() && Instant::now() < gone {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        children_running("whisper-server").is_empty(),
        "the server was killed"
    );
    assert!(run.percent() < 100);
    assert_eq!(run.session, 2);
}
