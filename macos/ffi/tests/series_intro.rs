//! "Mark the intro" through the FFI object, on a small series made on the spot: the same 20 s of noise (the
//! "opening") at different places in four episodes with different noise around it, and one episode without it.
//! Skips when no `ffmpeg` that can build the clips is found; the runs use the `ffmpeg` the app would use (the
//! bundled one has no raw PCM muxer, so the core's WAVE fallback is exercised too).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use lanterna_ffi::*;

const INTRO: f64 = 20.0;

fn first_file(candidates: &[String]) -> Option<String> {
    candidates.iter().find(|p| Path::new(p).is_file()).cloned()
}

fn app_ffmpeg() -> Option<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    first_file(&[
        std::env::var("LANTERNA_FFMPEG").unwrap_or_default(),
        format!("{home}/Library/Caches/lanterna-deps/universal/bin/ffmpeg"),
        "/opt/homebrew/bin/ffmpeg".into(),
    ])
}

/// Six voices of pseudo-random notes (the recipe of `tools/make-samples.sh`): `rate` notes a second at `level`.
fn notes(seed: f64, rate: u32, level: f64) -> String {
    let voices: String = (1..=6)
        .map(|v| {
            format!(
                "+sin(2*PI*(200+2800*abs(mod(sin(floor(t*{rate})*({seed}+{v}*7.31))*43758.5453,1)))*t)"
            )
        })
        .collect();
    format!("{level}*(0{voices})/6")
}

const MAKER: &str = "/opt/homebrew/bin/ffmpeg";

/// An episode: a quiet background of notes number `background` and, if `at` is given, the opening heard from
/// that second on. The audio is tagged English.
fn make_episode(file: &Path, at: Option<f64>, background: u32) -> bool {
    let total = 38.0;
    let mut args: Vec<String> = ["-y", "-v", "error", "-f", "lavfi", "-i"]
        .map(String::from)
        .into();
    args.push(format!("testsrc2=size=64x48:rate=5:d={total}"));
    args.extend(["-f".into(), "lavfi".into(), "-i".into()]);
    args.push(format!(
        "aevalsrc=exprs='{}+0.02*(random(0)-0.5)':s=16000:d={total}",
        notes(f64::from(background) * 31.0 + 3.137, 3, 0.05)
    ));
    let graph = if let Some(at) = at {
        args.extend(["-f".into(), "lavfi".into(), "-i".into()]);
        args.push(format!(
            "aevalsrc=exprs='{}':s=16000:d={INTRO}",
            notes(12.9898, 4, 0.9)
        ));
        let ms = (at * 1000.0) as u64;
        format!("[2:a]adelay={ms}|{ms}[i];[1:a][i]amix=inputs=2:normalize=0:duration=first[a]")
    } else {
        "[1:a]anull[a]".into()
    };
    args.extend(
        [
            "-filter_complex",
            &graph,
            "-map",
            "0:v",
            "-map",
            "[a]",
            "-t",
            "38",
            "-c:v",
            "libx264",
        ]
        .map(String::from),
    );
    args.extend(
        [
            "-preset", "veryfast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "64k",
        ]
        .map(String::from),
    );
    args.extend([
        "-metadata:s:a:0".into(),
        "language=eng".into(),
        file.to_string_lossy().into_owned(),
    ]);
    Command::new(MAKER)
        .args(&args)
        .output()
        .map(|o| {
            if !o.status.success() {
                eprintln!("ffmpeg: {}", String::from_utf8_lossy(&o.stderr));
            }
            o.status.success()
        })
        .unwrap_or(false)
}

#[derive(Debug, Clone, PartialEq)]
enum Event {
    Marked(u64, IntroFound),
    MarkFailed(u64, IntroFailure),
    Searched(u64, String, String, Option<IntroFound>),
    ScanDone(u64, u32, u32),
    NoMark(u64),
}

#[derive(Default)]
struct Recorder {
    events: Mutex<Vec<Event>>,
    changed: Condvar,
}

impl Recorder {
    fn push(&self, e: Event) {
        self.events.lock().unwrap().push(e);
        self.changed.notify_all();
    }

    fn wait(&self, what: &str, mut done: impl FnMut(&[Event]) -> bool) -> Vec<Event> {
        let deadline = Instant::now() + Duration::from_secs(120);
        let mut events = self.events.lock().unwrap();
        while !done(&events) {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "timed out waiting for {what}: {events:?}");
            events = self.changed.wait_timeout(events, left).unwrap().0;
        }
        events.clone()
    }

    fn take(&self) -> Vec<Event> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }
}

impl IntroObserver for Recorder {
    fn marked(&self, run: u64, found: IntroFound) {
        self.push(Event::Marked(run, found));
    }
    fn mark_failed(&self, run: u64, failure: IntroFailure) {
        self.push(Event::MarkFailed(run, failure));
    }
    fn searched(&self, run: u64, path: String, identity: String, found: Option<IntroFound>) {
        self.push(Event::Searched(run, path, identity, found));
    }
    fn scan_done(&self, run: u64, found: u32, total: u32) {
        self.push(Event::ScanDone(run, found, total));
    }
    fn no_mark(&self, run: u64) {
        self.push(Event::NoMark(run));
    }
}

struct Series {
    _dir: tempfile::TempDir,
    folder: PathBuf,
    data: PathBuf,
    files: Vec<PathBuf>,
    ffmpeg: String,
}

/// E01 has the opening at 4 s, E02 at 12 s, E03 at 1 s, E04 has none.
fn series() -> Option<Series> {
    let ffmpeg = app_ffmpeg()?;
    if !Path::new(MAKER).is_file() {
        return None;
    }
    let dir = tempfile::tempdir().ok()?;
    let folder = dir.path().join("show");
    std::fs::create_dir(&folder).ok()?;
    let spec = [(Some(4.0), 1), (Some(12.0), 2), (Some(1.0), 3), (None, 4)];
    let mut files = Vec::new();
    for (i, (at, background)) in spec.into_iter().enumerate() {
        let file = folder.join(format!("Intro Show - S01E0{}.mkv", i + 1));
        if !make_episode(&file, at, background) {
            return None;
        }
        files.push(file);
    }
    let data = dir.path().join("data");
    Some(Series {
        folder,
        data,
        files,
        ffmpeg,
        _dir: dir,
    })
}

fn start(series: &Series, recorder: &Arc<Recorder>) -> Arc<SeriesIntro> {
    SeriesIntro::new(
        Some(series.ffmpeg.clone()),
        Some(series.data.to_string_lossy().into_owned()),
        recorder.clone(),
    )
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn near(found: &Option<IntroFound>, start: f64) -> bool {
    found.is_some_and(|f| (f.start - start).abs() < 1.5 && (f.end - (start + INTRO)).abs() < 1.5)
}

#[test]
fn a_mark_in_one_episode_finds_the_opening_in_the_others() {
    let Some(series) = series() else {
        eprintln!("skipped: no ffmpeg that can build the clips");
        return;
    };
    let recorder = Arc::new(Recorder::default());
    let intro = start(&series, &recorder);
    let audio = intro_audio_track(
        vec![Track {
            id: 1,
            kind: TrackKind::Audio,
            title: None,
            lang: Some("eng".into()),
            codec: None,
            external: false,
            default: true,
            forced: false,
            albumart: false,
        }],
        Some(1),
    );
    assert_eq!(audio.map(|a| a.index), Some(0));
    let run = intro
        .clone()
        .mark(text(&series.files[0]), 4.0, 24.0, 0, None, 30.0);
    assert!(run > 0 && intro.is_scanning());
    // A lookup while the run is going is left to the run.
    assert_eq!(intro.clone().lookup(text(&series.files[1])), 0);
    let events = recorder.wait("the end of the search", |e| {
        e.iter().any(|x| matches!(x, Event::ScanDone(..)))
    });
    assert!(matches!(&events[0], Event::Marked(r, f) if *r == run && near(&Some(*f), 4.0)));
    let found = |file: &Path| {
        events.iter().find_map(|e| match e {
            Event::Searched(r, p, _, f) if *r == run && *p == text(file) => Some(*f),
            _ => None,
        })
    };
    assert!(
        near(&found(&series.files[1]).expect("E02 searched"), 12.0),
        "{events:?}"
    );
    assert!(
        near(&found(&series.files[2]).expect("E03 searched"), 1.0),
        "{events:?}"
    );
    assert_eq!(found(&series.files[3]), Some(None), "{events:?}");
    assert!(events.contains(&Event::ScanDone(run, 2, 3)), "{events:?}");
    assert!(!intro.is_scanning());

    // Opening an episode afterwards answers from what the core kept.
    recorder.take();
    let run = intro.clone().lookup(text(&series.files[1]));
    assert!(run > 0);
    let events = recorder.wait("the lookup", |e| !e.is_empty());
    assert!(matches!(&events[0], Event::Searched(r, _, _, f) if *r == run && near(f, 12.0)));

    // Forget: the mark and the answers go; the same lookup then finds no mark.
    assert!(intro.forget(text(&series.folder)));
    assert!(
        !series
            .data
            .join("marks")
            .read_dir()
            .is_ok_and(|mut d| d.next().is_some())
    );
    recorder.take();
    let run = intro.clone().lookup(text(&series.files[1]));
    let events = recorder.wait("the lookup after Forget", |e| !e.is_empty());
    assert_eq!(events, vec![Event::NoMark(run)]);
    // Forgetting again is harmless.
    assert!(intro.forget(text(&series.folder)));
}

#[test]
fn a_new_file_gets_its_answer_from_the_mark_and_a_bad_range_is_refused() {
    let Some(series) = series() else {
        return;
    };
    let recorder = Arc::new(Recorder::default());
    let intro = start(&series, &recorder);
    // 2 s are shorter than the shortest mark.
    let run = intro
        .clone()
        .mark(text(&series.files[0]), 4.0, 6.0, 0, None, 30.0);
    let events = recorder.wait("the refusal", |e| !e.is_empty());
    assert_eq!(events, vec![Event::MarkFailed(run, IntroFailure::BadRange)]);
    assert!(!series.data.join("marks").exists());
    // A mark that runs past the end of the episode is refused too.
    recorder.take();
    let run = intro
        .clone()
        .mark(text(&series.files[0]), 20.0, 40.0, 0, None, 30.0);
    let events = recorder.wait("the refusal", |e| !e.is_empty());
    assert_eq!(events, vec![Event::MarkFailed(run, IntroFailure::BadRange)]);
}

#[test]
fn cancelling_and_changing_a_file_in_the_middle_of_a_search_report_nothing_stale() {
    let Some(series) = series() else {
        return;
    };
    let recorder = Arc::new(Recorder::default());
    let intro = start(&series, &recorder);
    // Cancelled right after the start: whatever was in flight, nothing is reported after the cancel.
    intro
        .clone()
        .mark(text(&series.files[0]), 4.0, 24.0, 0, None, 30.0);
    intro.cancel();
    assert!(!intro.is_scanning());
    std::thread::sleep(Duration::from_secs(4));
    let seen = recorder.take();
    assert!(
        !seen.iter().any(|e| matches!(e, Event::ScanDone(..))),
        "a cancelled run finished: {seen:?}"
    );

    // A second run replaces the first one: only its number is reported.
    let first = intro
        .clone()
        .mark(text(&series.files[0]), 4.0, 24.0, 0, None, 30.0);
    let second = intro
        .clone()
        .mark(text(&series.files[0]), 4.0, 24.0, 0, None, 30.0);
    assert_ne!(first, second);
    let events = recorder.wait("the second run", |e| {
        e.iter()
            .any(|x| matches!(x, Event::ScanDone(r, ..) if *r == second))
    });
    assert!(
        events.iter().all(|e| match e {
            Event::Marked(r, _)
            | Event::MarkFailed(r, _)
            | Event::Searched(r, ..)
            | Event::ScanDone(r, ..) => *r == second,
            Event::NoMark(_) => false,
        }),
        "{events:?}"
    );

    // An episode that is replaced after it was searched is searched again, not answered from the old file.
    recorder.take();
    let changed = &series.files[2];
    let before = intro_identity(text(changed));
    assert!(before.is_some());
    assert!(make_episode(changed, Some(9.0), 11));
    assert_ne!(intro_identity(text(changed)), before);
    let run = intro.clone().lookup(text(changed));
    let events = recorder.wait("the lookup of the changed file", |e| !e.is_empty());
    assert!(
        matches!(&events[0], Event::Searched(_, _, id, _) if Some(id) == intro_identity(text(changed)).as_ref())
    );
    assert!(
        matches!(&events[0], Event::Searched(r, _, _, f) if *r == run && near(f, 9.0)),
        "{events:?}"
    );
}
