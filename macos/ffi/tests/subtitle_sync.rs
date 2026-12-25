//! The synchronization of a subtitle with the audio, against a real player and a clip made on the spot:
//! spoken sentences (macOS `say`) with their subtitle placed 2.5 s too late. Skips when libmpv, `say` or an
//! `ffmpeg` that can build the clip is missing; the run itself uses the `ffmpeg` the app would use.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use lanterna_ffi::*;

const SENTENCES: [&str; 8] = [
    "The quick brown fox jumps over the lazy dog near the river.",
    "Please close the window before you leave the house tonight.",
    "Nobody expected the storm to arrive so early in the morning.",
    "We are going to the market to buy fresh bread and some cheese.",
    "The train from the north station was late again this week.",
    "She opened the old book and began to read the first chapter.",
    "Tomorrow we will walk along the coast and watch the sunset.",
    "Remember to turn off the lights and lock the door behind you.",
];
const SLOT: f64 = 8.0;
const LATE: f64 = 2.5;
/// Silence before the first sentence.
const LEAD: f64 = 3.0;

fn mpv_path() -> Option<String> {
    let p = std::env::var("LANTERNA_MPV_DLL")
        .unwrap_or_else(|_| "/opt/homebrew/lib/libmpv.2.dylib".into());
    Path::new(&p).exists().then_some(p)
}

fn first_file(candidates: &[String]) -> Option<String> {
    candidates.iter().find(|p| Path::new(p).is_file()).cloned()
}

/// The `ffmpeg` the app would use: the override, the one the dependency build leaves, or Homebrew's.
fn app_ffmpeg() -> Option<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    first_file(&[
        std::env::var("LANTERNA_FFMPEG").unwrap_or_default(),
        format!("{home}/Library/Caches/lanterna-deps/universal/bin/ffmpeg"),
        "/opt/homebrew/bin/ffmpeg".into(),
    ])
}

fn srt_time(seconds: f64) -> String {
    let ms = (seconds * 1000.0).round() as u64;
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// How long the spoken sentence in `file` lasts, in seconds.
fn speech_seconds(ffprobe: &Path, file: &Path) -> Option<f64> {
    let out = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(file)
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

fn run(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .output()
        .map(|o| {
            if !o.status.success() {
                eprintln!("{program}: {}", String::from_utf8_lossy(&o.stderr));
            }
            o.status.success()
        })
        .unwrap_or(false)
}

/// Builds `clip.mkv` (a black picture, the speech, the late subtitle). Returns its path.
fn make_clip(dir: &Path, maker: &str) -> Option<PathBuf> {
    // `ffprobe` sits beside the `ffmpeg` that builds the clip.
    let ffprobe = Path::new(maker).with_file_name("ffprobe");
    let mut srt = String::new();
    let mut inputs: Vec<String> = Vec::new();
    for (i, text) in SENTENCES.iter().enumerate() {
        let voice = dir.join(format!("s{i}.aiff"));
        if !run("say", &["-o", voice.to_str()?, text]) {
            return None;
        }
        inputs.push(voice.to_string_lossy().into_owned());
        let start = LEAD + i as f64 * SLOT + LATE;
        srt += &format!(
            "{}\n{} --> {}\n{text}\n\n",
            i + 1,
            srt_time(start),
            srt_time(start + speech_seconds(&ffprobe, &voice)?)
        );
    }
    let srt_path = dir.join("late.srt");
    std::fs::write(&srt_path, srt).ok()?;
    let total = LEAD + SENTENCES.len() as f64 * SLOT + 3.0;
    let mut args: Vec<String> = vec!["-y".into(), "-v".into(), "error".into()];
    args.extend(
        ["-f", "lavfi", "-i"]
            .map(String::from)
            .into_iter()
            .chain([format!("color=c=black:s=160x120:r=10:d={total}")]),
    );
    for input in &inputs {
        args.extend(["-i".into(), input.clone()]);
    }
    args.extend(["-i".into(), srt_path.to_string_lossy().into_owned()]);
    let mut graph = String::new();
    for i in 0..SENTENCES.len() {
        let delay = ((LEAD + i as f64 * SLOT) * 1000.0) as u64;
        graph += &format!("[{}:a]aresample=44100,adelay={delay}|{delay}[a{i}];", i + 1);
    }
    for i in 0..SENTENCES.len() {
        graph += &format!("[a{i}]");
    }
    graph += &format!("amix=inputs={}:normalize=0[out]", SENTENCES.len());
    let subtitle_input = (SENTENCES.len() + 1).to_string();
    let clip = dir.join("clip.mkv");
    for extra in [
        "-filter_complex",
        graph.as_str(),
        "-map",
        "0:v",
        "-map",
        "[out]",
        "-map",
        subtitle_input.as_str(),
        "-c:v",
        "mjpeg",
        "-c:a",
        "pcm_s16le",
        "-c:s",
        "srt",
        "-t",
        &total.to_string(),
        clip.to_str()?,
    ] {
        args.push(extra.into());
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run(maker, &refs).then_some(clip)
}

struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        eprintln!("{}: {}", record.target(), record.args());
    }
    fn flush(&self) {}
}

struct Quiet {
    loaded: Mutex<bool>,
    cv: Condvar,
}

impl PlayerListener for Quiet {
    fn on_state_changed(&self, _: PlaybackState) {}
    fn on_file_loaded(&self, _: MediaInfo) {
        *self.loaded.lock().unwrap() = true;
        self.cv.notify_all();
    }
    fn on_end_of_file(&self, _: EndReason) {}
    fn on_error(&self, _: String) {}
    fn on_address_error(&self, _: String) {}
    fn on_playback_restarted(&self) {}
    fn on_file_skipped(&self, _: String) {}
    fn on_slow_playback(&self) {}
    fn on_log_colors_unavailable(&self, _: String, _: String) {}
    fn on_hdr_picture_changed(&self, _: bool) {}
    fn on_picture_rotation_saved(&self, _: bool) {}
    fn on_edit_ready(&self, _: Option<Arc<EditFailure>>) {}
    fn on_edit_saved(&self, _: EditSaveEnd) {}
    fn on_edit_ended(&self, _: EditEnd) {}
    fn on_file_preparing(&self, _: bool) {}
    fn on_model_refused(&self, _: Option<String>) {}
    fn on_tracks_changed(&self, _tracks: Vec<Track>) {}
    fn on_projection_changed(&self, _: Projection) {}
}

#[derive(Default)]
struct Watch {
    progress: Mutex<Vec<u8>>,
    ready: Mutex<Vec<Instant>>,
    outcome: Mutex<Option<SubtitleSyncOutcome>>,
    cv: Condvar,
}

impl SubtitleSyncObserver for Watch {
    fn progress(&self, _run: u64, percent: u8) {
        self.progress.lock().unwrap().push(percent);
    }
    fn ready(&self) {
        self.ready.lock().unwrap().push(Instant::now());
    }
    fn finished(&self, outcome: SubtitleSyncOutcome) {
        *self.outcome.lock().unwrap() = Some(outcome);
        self.cv.notify_all();
    }
}

impl Watch {
    fn wait(&self, seconds: u64) -> Option<SubtitleSyncOutcome> {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        let mut g = self.outcome.lock().unwrap();
        while g.is_none() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            g = self.cv.wait_timeout(g, left).unwrap().0;
        }
        g.clone()
    }
}

#[test]
fn spoken_clip_with_late_subtitle_is_synchronized_and_undone() {
    let (Some(mpv), Some(ffmpeg)) = (mpv_path(), app_ffmpeg()) else {
        eprintln!("skipping: libmpv or ffmpeg not found");
        return;
    };
    let _ = log::set_logger(&Stderr).map(|()| log::set_max_level(log::LevelFilter::Debug));
    let work = tempfile::tempdir().unwrap();
    let Some(clip) = make_clip(work.path(), "/opt/homebrew/bin/ffmpeg")
        .or_else(|| make_clip(work.path(), &ffmpeg))
    else {
        eprintln!("skipping: cannot build the clip (`say` or an ffmpeg with encoders is missing)");
        return;
    };
    let data = work.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let listener = Arc::new(Quiet {
        loaded: Mutex::new(false),
        cv: Condvar::new(),
    });
    let settings = load_settings(data.to_string_lossy().into_owned(), None).unwrap();
    let player = Player::new(
        mpv,
        data.to_string_lossy().into_owned(),
        false,
        ["ao", "vo"]
            .map(|key| MpvOption {
                key: key.into(),
                value: "null".into(),
            })
            .to_vec(),
        settings,
        listener.clone(),
        None,
    )
    .unwrap();
    let path = clip.to_string_lossy().into_owned();
    player.open(path.clone()).unwrap();
    {
        let mut loaded = listener.loaded.lock().unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        while !*loaded {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "the clip did not load");
            loaded = listener.cv.wait_timeout(loaded, left).unwrap().0;
        }
    }
    // The subtitle is the clip's first subtitle: the automatic choice leaves it off for a clip in no language.
    let deadline = Instant::now() + Duration::from_secs(10);
    while player.state().audio_track.is_none() {
        assert!(Instant::now() < deadline, "no audio track selected");
        std::thread::sleep(Duration::from_millis(50));
    }
    player.select_subtitle(Some(1)).unwrap();
    while player.state().subtitle_track != Some(1) {
        assert!(Instant::now() < deadline, "the subtitle was not selected");
        std::thread::sleep(Duration::from_millis(50));
    }
    let watch = Arc::new(Watch::default());
    let cache = work.path().join("cache");
    let sync = SubtitleSync::new(
        player.clone(),
        Some(ffmpeg),
        Some(cache.to_string_lossy().into_owned()),
        watch.clone(),
    );
    assert!(sync.start(path.clone(), "Synchronized".into()).is_some());
    assert!(sync.is_running());
    assert!(
        sync.start(path.clone(), "Again".into()).is_none(),
        "one run at a time"
    );
    let outcome = watch.wait(180).expect("the run did not finish");
    let SubtitleSyncOutcome::Done { shift_ms, .. } = outcome else {
        panic!("not synchronized: {outcome:?}");
    };
    // The subtitles were 2.5 s late: they move earlier by about that much.
    assert!(
        (shift_ms + (LATE * 1000.0) as i64).abs() < 400,
        "shift {shift_ms} ms"
    );
    assert!(!sync.is_running());
    let progress = watch.progress.lock().unwrap().clone();
    assert!(progress.windows(2).all(|w| w[0] < w[1]), "{progress:?}");
    assert_eq!(
        watch.ready.lock().unwrap().len(),
        1,
        "told once before the track changes"
    );
    assert!(player.subtitle_preferences().can_undo_sync);
    assert_eq!(player.file_preferences().sub_delay, None);
    assert!(player.undo_subtitle_sync().unwrap());
    assert!(!player.subtitle_preferences().can_undo_sync);
    // The user's subtitle file is untouched.
    assert!(work.path().join("late.srt").is_file());
    player.shutdown();
}

#[test]
fn without_ffmpeg_the_run_is_refused_at_once() {
    let Some(mpv) = mpv_path() else {
        eprintln!("skipping: libmpv not found");
        return;
    };
    let work = tempfile::tempdir().unwrap();
    let data = work.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let listener = Arc::new(Quiet {
        loaded: Mutex::new(false),
        cv: Condvar::new(),
    });
    let settings = load_settings(data.to_string_lossy().into_owned(), None).unwrap();
    let player = Player::new(
        mpv,
        data.to_string_lossy().into_owned(),
        false,
        vec![],
        settings,
        listener,
        None,
    )
    .unwrap();
    let watch = Arc::new(Watch::default());
    let sync = SubtitleSync::new(
        player.clone(),
        Some("/nonexistent/ffmpeg".into()),
        None,
        watch.clone(),
    );
    assert_eq!(sync.start("/x/clip.mkv".into(), "x".into()), Some(0));
    assert_eq!(
        watch.wait(5),
        Some(SubtitleSyncOutcome::Refused {
            reason: SubtitleSyncRefusal::MissingFfmpeg
        })
    );
    assert!(!sync.is_running());
    player.shutdown();
}
