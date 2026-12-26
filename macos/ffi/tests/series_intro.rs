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

struct Series {
    _dir: tempfile::TempDir,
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
        data,
        files,
        ffmpeg,
        _dir: dir,
    })
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Counts the calls of `reports_waiting`, which come from the worker threads.
#[derive(Default)]
struct Waiting {
    count: Mutex<usize>,
    changed: Condvar,
}

impl SeriesObserver for Waiting {
    fn reports_waiting(&self) {
        *self.count.lock().unwrap() += 1;
        self.changed.notify_all();
    }
}

impl Waiting {
    fn count(&self) -> usize {
        *self.count.lock().unwrap()
    }

    /// Waits a moment for another call after `seen`.
    fn wait_after(&self, seen: usize) {
        let count = self.count.lock().unwrap();
        let _ = self
            .changed
            .wait_timeout_while(count, Duration::from_millis(100), |c| *c <= seen);
    }
}

/// The window's series session on a series of clips, driven as the app drives it.
struct Window {
    session: Arc<SeriesSession>,
    waiting: Arc<Waiting>,
    series: Series,
    load: i64,
}

fn facts(position: f64) -> SeriesFacts {
    SeriesFacts {
        now_ms: 1_000,
        position,
        paused: false,
        eof_reached: false,
        passthrough: false,
        has_media: true,
        loading: false,
        series_profile: true,
        pip: false,
        casting: false,
        overlay_open: false,
        question_open: false,
        is_last: false,
        can_step: true,
        selection: false,
        repeat: Repeat::Off,
        ab_loop: false,
        skip_mode: SkipMode::Ask,
        auto_next: true,
        sleep_action: SleepAction::Pause,
        converting: false,
    }
}

fn input(path: &Path) -> IntroInput {
    IntroInput {
        path: text(path),
        duration: 38.0,
        tracks: vec![Track {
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
        audio_track: Some(1),
        series_profile: true,
        insta360_preview: false,
    }
}

/// The texts of the notices among `effects` (without translations, a text is its key).
fn notices(effects: &[SeriesEffect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|e| match e {
            SeriesEffect::Notice { notice } => Some(notice.text.clone()),
            _ => None,
        })
        .collect()
}

impl Window {
    fn new() -> Option<Window> {
        let series = series()?;
        let waiting = Arc::new(Waiting::default());
        let session = SeriesSession::new(waiting.clone());
        session.attach_intro(
            Some(series.ffmpeg.clone()),
            Some(series.data.to_string_lossy().into_owned()),
        );
        Some(Window {
            session,
            waiting,
            series,
            load: 0,
        })
    }

    fn file(&self, index: usize) -> IntroInput {
        input(&self.series.files[index])
    }

    /// Opens episode `index` as a new load.
    fn open(&mut self, index: usize) -> Vec<SeriesEffect> {
        self.load += 1;
        self.session
            .loaded(self.load, Vec::new(), self.file(index), None, facts(0.0))
    }

    fn mark(&self, index: usize, start: f64, end: f64) -> Vec<SeriesEffect> {
        let file = Some(self.file(index));
        let mut effects = self
            .session
            .mark_intro_start(file.clone(), start, facts(start));
        effects.extend(self.session.mark_intro_end(file, end, facts(end)));
        effects
    }

    /// What the reports that arrived so far do.
    fn pump(&self, index: usize) -> Vec<SeriesEffect> {
        self.session
            .intro_reports(Some(self.file(index)), facts(0.0))
    }

    /// Pumps the reports, adding to `seen`, until `done` says so.
    fn wait_for(
        &self,
        index: usize,
        what: &str,
        mut seen: Vec<SeriesEffect>,
        done: impl Fn(&[SeriesEffect]) -> bool,
    ) -> Vec<SeriesEffect> {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let before = self.waiting.count();
            seen.extend(self.pump(index));
            if done(&seen) {
                return seen;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {seen:?}"
            );
            self.waiting.wait_after(before);
        }
    }

    /// Waits until the skip button offers the intro at `position` of episode `index`.
    fn wait_offer(&self, index: usize, position: f64) {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            self.pump(index);
            self.session.tick(facts(position));
            if matches!(
                self.session.skip_shown(),
                SkipShown::Offer {
                    kind: ChapterKind::Intro
                }
            ) {
                return;
            }
            assert!(Instant::now() < deadline, "no intro offered at {position}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Where skipping at `position` goes.
    fn skip_target(&self, position: f64) -> Option<f64> {
        self.session
            .skip_now(facts(position))
            .iter()
            .find_map(|e| match e {
                SeriesEffect::Seek { load, target } if *load == self.load => Some(*target),
                _ => None,
            })
    }
}

fn found_in(effects: &[SeriesEffect]) -> bool {
    notices(effects)
        .iter()
        .any(|t| t == "intro_found_in" || t == "intro_marked")
}

#[test]
fn a_mark_in_one_episode_offers_the_opening_in_the_others_and_forget_takes_it_away() {
    let Some(mut window) = Window::new() else {
        eprintln!("skipped: no ffmpeg that can build the clips");
        return;
    };
    window.open(0);
    let menu = window.session.intro_menu(Some(window.file(0)), facts(4.0));
    assert!(menu.can_mark && menu.start_at.is_none() && !menu.has_mark);
    let started = window
        .session
        .mark_intro_start(Some(window.file(0)), 4.0, facts(4.0));
    assert_eq!(notices(&started), vec!["intro_start_set".to_string()]);
    let menu = window.session.intro_menu(Some(window.file(0)), facts(5.0));
    assert_eq!(menu.start_at, Some(4.0));
    let ended = window
        .session
        .mark_intro_end(Some(window.file(0)), 24.0, facts(24.0));
    assert_eq!(notices(&ended), vec!["intro_learning".to_string()]);
    window.wait_for(0, "the end of the search", Vec::new(), found_in);
    assert!(
        window
            .session
            .intro_menu(Some(window.file(0)), facts(5.0))
            .has_mark
    );
    // The marked episode offers its own stretch.
    window.wait_offer(0, 5.0);
    let target = window.skip_target(5.0).expect("a seek");
    assert!((target - 24.0).abs() < 0.1, "{target}");

    // The others get it when they open, from what the core kept or from a lookup.
    for (index, start) in [(1, 12.0), (2, 1.0)] {
        window.open(index);
        window.wait_offer(index, start + 1.0);
        let target = window.skip_target(start + 1.0).expect("a seek");
        assert!((target - (start + INTRO)).abs() < 1.5, "{target}");
    }
    // The episode without the opening offers nothing.
    let seen = window.waiting.count();
    window.open(3);
    // The lookup may report, or be answered from what the core kept: give a report a moment.
    for _ in 0..30 {
        if window.waiting.count() != seen {
            break;
        }
        window.waiting.wait_after(seen);
    }
    window.pump(3);
    window.session.tick(facts(5.0));
    assert_eq!(window.session.skip_shown(), SkipShown::Hidden);

    // Forget: the button goes at once and the mark stays gone, also for a file opened afterwards.
    window.open(1);
    window.wait_offer(1, 13.0);
    let cleared = window
        .session
        .clear_intro(Some(window.file(1)), facts(13.0));
    assert_eq!(notices(&cleared), vec!["intro_cleared".to_string()]);
    window.session.tick(facts(13.0));
    assert_eq!(window.session.skip_shown(), SkipShown::Hidden);
    assert!(
        !window
            .session
            .intro_menu(Some(window.file(1)), facts(13.0))
            .has_mark
    );
    assert!(
        !window
            .series
            .data
            .join("marks")
            .read_dir()
            .is_ok_and(|mut d| d.next().is_some())
    );
    window.open(2);
    std::thread::sleep(Duration::from_millis(1_500));
    window.pump(2);
    window.session.tick(facts(2.0));
    assert_eq!(window.session.skip_shown(), SkipShown::Hidden);
    window.session.close_intro();
}

#[test]
fn a_bad_range_is_refused_and_nothing_is_kept() {
    let Some(mut window) = Window::new() else {
        return;
    };
    window.open(0);
    // 2 s are shorter than the shortest mark.
    let first = window.mark(0, 4.0, 6.0);
    let seen = window.wait_for(0, "the refusal", first, |e| {
        notices(e).iter().any(|t| t == "intro_bad_range")
    });
    assert!(seen.iter().any(|e| matches!(
        e,
        SeriesEffect::Notice { notice } if notice.severity == SeriesSeverity::Warning
    )));
    assert!(!window.series.data.join("marks").exists());
    // A mark that runs past the end of the episode is refused too.
    let second = window.mark(0, 20.0, 40.0);
    window.wait_for(0, "the second refusal", second, |e| {
        notices(e).iter().any(|t| t == "intro_bad_range")
    });
    window.session.close_intro();
}

#[test]
fn closing_the_intro_and_marking_again_report_nothing_stale() {
    let Some(mut window) = Window::new() else {
        return;
    };
    window.open(0);
    // Closed right after the start: whatever was in flight, nothing is acted on after it.
    window.mark(0, 4.0, 24.0);
    window.session.close_intro();
    std::thread::sleep(Duration::from_secs(4));
    let seen = window.pump(0);
    assert!(!found_in(&seen), "a closed run finished: {seen:?}");

    // A second mark replaces the first: its end is told once.
    window.mark(0, 4.0, 24.0);
    let mut seen = window.mark(0, 4.0, 24.0);
    seen = window.wait_for(0, "the second run", seen, found_in);
    std::thread::sleep(Duration::from_secs(1));
    seen.extend(window.pump(0));
    let ends = notices(&seen)
        .iter()
        .filter(|t| *t == "intro_found_in" || *t == "intro_marked")
        .count();
    assert_eq!(ends, 1, "{seen:?}");

    // An episode that is replaced after it was searched is searched again, not answered from the old file.
    let changed = window.series.files[2].clone();
    assert!(make_episode(&changed, Some(9.0), 11));
    window.open(2);
    window.wait_offer(2, 10.0);
    let target = window.skip_target(10.0).expect("a seek");
    assert!((target - (9.0 + INTRO)).abs() < 1.5, "{target}");
    window.session.close_intro();
}
