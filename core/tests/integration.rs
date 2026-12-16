//! Integration tests against the real libmpv. Skipped (with a message) when the DLL is missing.
//! Every test runs under a timeout and tests are serialised so timing stays predictable.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lanterna_core::mpv::MpvLib;
use lanterna_core::{
    CoreError, EndReason, MediaInfo, PlaybackState, Player, PlayerConfig, PlayerListener, ResumeRules,
    RenderHost, ResumeStore, SeekPrecision, Settings, SubtitleMode, ThumbnailGenerator, Track, TrackKind,
};

static SERIAL: Mutex<()> = Mutex::new(());

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("core/ has a parent").to_path_buf()
}

/// libmpv candidates per platform, after `LANTERNA_MPV_DLL`: the repository's `vendor/libmpv`
/// first, then the usual system locations.
fn default_libmpv_candidates() -> Vec<PathBuf> {
    let vendor = repo_root().join("vendor").join("libmpv");
    if cfg!(windows) {
        vec![vendor.join("libmpv-2.dll")]
    } else if cfg!(target_os = "macos") {
        vec![
            vendor.join("libmpv.2.dylib"),
            vendor.join("libmpv.dylib"),
            PathBuf::from("/opt/homebrew/lib/libmpv.dylib"),
            PathBuf::from("/usr/local/lib/libmpv.dylib"),
        ]
    } else {
        vec![vendor.join("libmpv.so.2"), PathBuf::from("/usr/lib/x86_64-linux-gnu/libmpv.so.2"), PathBuf::from("/usr/lib/libmpv.so.2")]
    }
}

fn dll() -> Option<PathBuf> {
    let candidates = match std::env::var_os("LANTERNA_MPV_DLL") {
        Some(p) => vec![PathBuf::from(p)],
        None => default_libmpv_candidates(),
    };
    let found = candidates.iter().find(|p| p.is_file()).cloned();
    if found.is_none() {
        eprintln!("SKIPPED: libmpv not found (tried {candidates:?}); set LANTERNA_MPV_DLL");
    }
    found
}

fn sample(name: &str) -> PathBuf {
    let dir = std::env::var_os("LANTERNA_SAMPLES").map(PathBuf::from).unwrap_or_else(|| repo_root().join("samples"));
    dir.join(name)
}

/// Runs `f` on a thread and fails the test if it does not finish within `secs`.
fn run<F: FnOnce(PathBuf) + Send + 'static>(secs: u64, f: F) {
    let Some(dll) = dll() else { return };
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        f(dll);
        let _ = tx.send(());
    });
    match rx.recv_timeout(Duration::from_secs(secs)) {
        Ok(()) => handle.join().expect("test body panicked"),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            handle.join().expect("test body panicked");
        }
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => panic!("test timed out after {secs}s (hang?)"),
    }
}

fn wait_for(secs: u64, what: &str, mut cond: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if cond() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out waiting for: {what}");
}

#[derive(Default)]
struct Recorder {
    loaded: Mutex<Vec<MediaInfo>>,
    eof: Mutex<Vec<EndReason>>,
    errors: Mutex<Vec<String>>,
    states: AtomicUsize,
    restarts: AtomicUsize,
    /// Everything the listener saw, in order, with the time of the call.
    log: Mutex<Vec<(Instant, Ev)>>,
    tracks_changed: Mutex<Vec<Vec<Track>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ev {
    Loaded,
    Restarted,
    TracksChanged,
}

impl PlayerListener for Recorder {
    fn on_state_changed(&self, _state: PlaybackState) {
        self.states.fetch_add(1, Ordering::SeqCst);
    }
    fn on_file_loaded(&self, info: MediaInfo) {
        self.log.lock().unwrap().push((Instant::now(), Ev::Loaded));
        self.loaded.lock().unwrap().push(info);
    }
    fn on_end_of_file(&self, reason: EndReason) {
        self.eof.lock().unwrap().push(reason);
    }
    fn on_error(&self, message: String) {
        self.errors.lock().unwrap().push(message);
    }
    fn on_playback_restarted(&self) {
        self.log.lock().unwrap().push((Instant::now(), Ev::Restarted));
        self.restarts.fetch_add(1, Ordering::SeqCst);
    }
    fn on_tracks_changed(&self, tracks: Vec<Track>) {
        self.log.lock().unwrap().push((Instant::now(), Ev::TracksChanged));
        self.tracks_changed.lock().unwrap().push(tracks);
    }
}

struct Fixture {
    player: Arc<Player>,
    rec: Arc<Recorder>,
    data: tempfile::TempDir,
}

fn start(dll: &Path, tweak: impl FnOnce(&mut PlayerConfig)) -> Fixture {
    let data = tempfile::tempdir().unwrap();
    let mut cfg = PlayerConfig::new(dll.to_path_buf(), data.path().to_path_buf());
    cfg.settings.audio_languages = vec!["en".into()];
    cfg.settings.subtitle_languages = vec!["it".into()];
    tweak(&mut cfg);
    let rec = Arc::new(Recorder::default());
    let player = Player::new(cfg, rec.clone()).expect("player");
    Fixture { player, rec, data }
}

fn open_and_wait(f: &Fixture, name: &str) -> MediaInfo {
    let before = f.rec.loaded.lock().unwrap().len();
    f.player.open(&sample(name)).unwrap();
    wait_for(20, "file loaded", || f.rec.loaded.lock().unwrap().len() > before);
    f.rec.loaded.lock().unwrap().last().unwrap().clone()
}

#[test]
fn lib_loads_and_reports_version() {
    run(30, |dll| {
        let lib = MpvLib::load(&dll).unwrap();
        assert!(lib.client_api_version() >> 16 >= 2);
        assert!(!lib.error_string(-4).is_empty());
        assert!(matches!(MpvLib::load(Path::new("Z:/nope/libmpv.dll")), Err(CoreError::LibraryLoad(_))));
    });
}

#[test]
fn open_reports_file_loaded_and_duration() {
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "h264-1080p.mp4");
        assert!((info.duration - 30.0).abs() < 1.0, "duration {}", info.duration);
        assert_eq!((info.video_width, info.video_height), (1920, 1080));
        assert!(info.tracks.iter().any(|t| t.kind == TrackKind::Video));
        wait_for(10, "state duration", || f.player.state().duration > 29.0);
        wait_for(10, "playback advances", || f.player.state().position > 0.3);
        assert!(f.rec.states.load(Ordering::SeqCst) > 0);
        assert!(f.player.state().path.is_some());
        f.player.shutdown();
    });
}

#[test]
fn hevc_hdr_sample_opens() {
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "hevc10-hdr10-2160p.mp4");
        assert!((info.duration - 15.0).abs() < 1.0);
        assert_eq!(info.video_width, 3840);
        f.player.shutdown();
    });
}

#[test]
fn pause_seek_volume_speed_mute_reflected_in_state() {
    run(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "h264-1080p.mp4");
        let p = &f.player;

        p.set_paused(true).unwrap();
        wait_for(10, "paused", || p.state().paused);
        p.toggle_pause().unwrap();
        wait_for(10, "unpaused", || !p.state().paused);
        p.set_paused(true).unwrap();
        wait_for(10, "paused again", || p.state().paused);

        p.seek_absolute(20.0).unwrap();
        wait_for(10, "seek absolute", || (p.state().position - 20.0).abs() < 1.5);
        p.seek_relative(-10.0).unwrap();
        wait_for(10, "seek relative", || (p.state().position - 10.0).abs() < 1.5);

        p.set_volume(55.0).unwrap();
        wait_for(10, "volume", || (p.state().volume - 55.0).abs() < 0.01);
        p.set_volume(500.0).unwrap();
        wait_for(10, "volume clamped", || (p.state().volume - 130.0).abs() < 0.01);
        p.set_muted(true).unwrap();
        wait_for(10, "muted", || p.state().muted);

        p.set_speed(2.0).unwrap();
        wait_for(10, "speed", || (p.state().speed - 2.0).abs() < 0.01);
        p.set_speed(100.0).unwrap();
        wait_for(10, "speed clamped", || (p.state().speed - 4.0).abs() < 0.01);

        assert!(matches!(p.set_volume(f64::NAN), Err(CoreError::InvalidArgument(_))));
        p.shutdown();
    });
}

#[test]
fn mkv_media_info_lists_tracks() {
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "multi-audio-subs.mkv");
        let audio: Vec<_> = info.tracks.iter().filter(|t| t.kind == TrackKind::Audio).collect();
        let subs: Vec<_> = info.tracks.iter().filter(|t| t.kind == TrackKind::Subtitle).collect();
        assert_eq!(audio.len(), 2, "{:?}", info.tracks);
        assert_eq!(subs.len(), 1);
        let langs: Vec<_> = audio.iter().filter_map(|t| t.lang.as_deref()).collect();
        assert!(langs.contains(&"ita") && langs.contains(&"eng"), "{langs:?}");
        assert_eq!(subs[0].lang.as_deref(), Some("ita"));
        assert!(!subs[0].external);
        assert!((info.duration - 20.0).abs() < 1.0);
        f.player.shutdown();
    });
}

#[test]
fn track_choice_is_applied_on_file_loaded() {
    run(90, |dll| {
        // English audio preferred, Italian subtitles wanted: the audio is not Italian, so auto shows them.
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "multi-audio-subs.mkv");
        let id_of = |lang: &str| info.tracks.iter().find(|t| t.kind == TrackKind::Audio && t.lang.as_deref() == Some(lang)).unwrap().id;
        let sub_id = info.tracks.iter().find(|t| t.kind == TrackKind::Subtitle).unwrap().id;
        wait_for(10, "eng audio + ita sub", || {
            let s = f.player.state();
            s.audio_track == Some(id_of("eng")) && s.subtitle_track == Some(sub_id)
        });
        f.player.shutdown();

        // Italian audio preferred: the auto mode shows no subtitle.
        let f = start(&dll, |c| c.settings.audio_languages = vec!["it".into()]);
        let info = open_and_wait(&f, "multi-audio-subs.mkv");
        let ita = info.tracks.iter().find(|t| t.kind == TrackKind::Audio && t.lang.as_deref() == Some("ita")).unwrap().id;
        wait_for(10, "ita audio", || f.player.state().audio_track == Some(ita));
        wait_for(10, "no subtitle", || f.player.state().subtitle_track.is_none());
        f.player.shutdown();

        // Always: subtitle shown whatever the audio.
        let f = start(&dll, |c| {
            c.settings.audio_languages = vec!["it".into()];
            c.settings.subtitle_mode = SubtitleMode::Always;
        });
        open_and_wait(&f, "multi-audio-subs.mkv");
        wait_for(10, "subtitle on", || f.player.state().subtitle_track.is_some());
        f.player.select_subtitle(None).unwrap();
        wait_for(10, "subtitle off", || f.player.state().subtitle_track.is_none());
        f.player.shutdown();
    });
}

#[test]
fn external_subtitle_can_be_added() {
    run(60, |dll| {
        let f = start(&dll, |c| c.settings.subtitle_mode = SubtitleMode::Off);
        open_and_wait(&f, "h264-1080p.mp4");
        assert!(f.player.state().subtitle_track.is_none());
        f.player.add_subtitle_file(&sample("subs.ass")).unwrap();
        wait_for(10, "external subtitle selected", || f.player.state().subtitle_track.is_some());
        f.player.shutdown();
    });
}

#[test]
fn resume_is_written_and_applied_on_reopen() {
    run(120, |dll| {
        let data = tempfile::tempdir().unwrap();
        let rules = ResumeRules { min_position: 5.0, end_margin: 3.0, max_fraction: 0.95 };
        let make = |dll: &Path| {
            let mut cfg = PlayerConfig::new(dll.to_path_buf(), data.path().to_path_buf());
            cfg.resume_rules = rules;
            let rec = Arc::new(Recorder::default());
            (Player::new(cfg, rec.clone()).unwrap(), rec)
        };

        let (p, rec) = make(&dll);
        p.open(&sample("h264-1080p.mp4")).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        p.seek_absolute(20.0).unwrap();
        wait_for(10, "seek", || (p.state().position - 20.0).abs() < 1.5);
        wait_for(10, "resume.json written", || {
            let store = ResumeStore::load(data.path());
            store.len() == 1 && std::fs::read_to_string(data.path().join("resume.json")).unwrap().contains("\"position\":")
        });
        p.set_paused(true).unwrap();
        p.shutdown();
        drop(p);

        let (p, rec) = make(&dll);
        p.open(&sample("h264-1080p.mp4")).unwrap();
        wait_for(20, "loaded again", || !rec.loaded.lock().unwrap().is_empty());
        wait_for(10, "resumed near 20s", || {
            let pos = p.state().position;
            (18.0..26.0).contains(&pos)
        });
        p.shutdown();
    });
}

#[test]
fn reaching_the_end_clears_the_resume_entry() {
    run(120, |dll| {
        let data = tempfile::tempdir().unwrap();
        let mut cfg = PlayerConfig::new(dll.clone(), data.path().to_path_buf());
        cfg.resume_rules = ResumeRules { min_position: 2.0, end_margin: 1.0, max_fraction: 0.95 };
        let rec = Arc::new(Recorder::default());
        let p = Player::new(cfg, rec.clone()).unwrap();
        p.open(&sample("multi-audio-subs.mkv")).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        p.seek_absolute(10.0).unwrap();
        wait_for(10, "entry stored", || ResumeStore::load(data.path()).len() == 1);
        p.set_speed(4.0).unwrap();
        p.seek_absolute(18.0).unwrap();
        wait_for(30, "end of file", || rec.eof.lock().unwrap().contains(&EndReason::Eof));
        assert!(p.state().eof_reached);
        wait_for(10, "entry cleared", || ResumeStore::load(data.path()).is_empty());
        p.shutdown();
    });
}

#[test]
fn truncated_file_does_not_panic() {
    run(60, |dll| {
        let f = start(&dll, |_| {});
        f.player.open(&sample("truncated.mp4")).unwrap();
        wait_for(30, "error or end of playback", || {
            !f.rec.errors.lock().unwrap().is_empty() || !f.rec.eof.lock().unwrap().is_empty()
        });
        let errors = f.rec.errors.lock().unwrap().clone();
        assert!(!errors.is_empty(), "no error reported for a damaged file");
        assert!(f.rec.eof.lock().unwrap().contains(&EndReason::Error));
        // The player stays usable.
        open_and_wait(&f, "multi-audio-subs.mkv");
        f.player.shutdown();
    });
}

#[test]
fn bad_input_is_an_error_not_a_panic() {
    run(60, |dll| {
        let f = start(&dll, |_| {});
        assert!(f.player.open(Path::new("Z:/missing/none.mkv")).is_err());
        assert!(f.player.seek_absolute(f64::INFINITY).is_err());
        // No file loaded: commands that need one must fail or no-op, never panic.
        let _ = f.player.next_chapter();
        let _ = f.player.previous_chapter();
        let _ = f.player.select_audio(99);
        let _ = f.player.seek_absolute(5.0);
        assert!(!f.player.next_in_folder().unwrap());
        assert!(!f.player.previous_in_folder().unwrap());
        f.player.shutdown();
    });
}

#[test]
fn folder_navigation_walks_natural_order() {
    run(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        for n in ["ep2.mkv", "ep10.mkv"] {
            std::fs::copy(sample("multi-audio-subs.mkv"), dir.path().join(n)).unwrap();
        }
        let f = start(&dll, |_| {});
        f.player.open(&dir.path().join("ep2.mkv")).unwrap();
        wait_for(20, "ep2 loaded", || f.rec.loaded.lock().unwrap().len() == 1);
        assert!(!f.player.previous_in_folder().unwrap());
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "ep10 loaded", || f.rec.loaded.lock().unwrap().len() == 2);
        assert!(f.rec.loaded.lock().unwrap()[1].path.ends_with("ep10.mkv"));
        assert!(!f.player.next_in_folder().unwrap());
        assert!(f.player.previous_in_folder().unwrap());
        wait_for(20, "back to ep2", || f.rec.loaded.lock().unwrap().len() == 3);
        f.player.shutdown();
    });
}

#[test]
fn chapter_commands_are_safe_without_chapters() {
    run(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "h264-1080p.mp4");
        f.player.next_chapter().unwrap();
        f.player.previous_chapter().unwrap();
        f.player.shutdown();
    });
}

#[test]
fn screenshot_works_or_fails_cleanly_headless() {
    run(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "h264-1080p.mp4");
        let out = f.data.path().join("shot.png");
        match f.player.screenshot(&out) {
            Ok(()) => assert!(out.is_file()),
            Err(e) => eprintln!("screenshot unavailable with vo=null (expected): {e}"),
        }
        f.player.shutdown();
    });
}

#[test]
fn shutdown_is_clean_idempotent_and_blocks_further_use() {
    run(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "h264-1080p.mp4");
        let t = Instant::now();
        f.player.shutdown();
        f.player.shutdown();
        assert!(t.elapsed() < Duration::from_secs(10), "shutdown took {:?}", t.elapsed());
        assert!(matches!(f.player.toggle_pause(), Err(CoreError::Shutdown)));
        assert!(matches!(f.player.open(&sample("h264-1080p.mp4")), Err(CoreError::Shutdown)));

        // Dropping without an explicit shutdown must not hang either.
        let g = start(&dll, |_| {});
        open_and_wait(&g, "multi-audio-subs.mkv");
        drop(g);
    });
}

#[test]
fn listener_panic_does_not_kill_the_player() {
    struct Bad(AtomicUsize);
    impl PlayerListener for Bad {
        fn on_state_changed(&self, _: PlaybackState) {
            self.0.fetch_add(1, Ordering::SeqCst);
            panic!("boom");
        }
        fn on_file_loaded(&self, _: MediaInfo) {
            panic!("boom");
        }
        fn on_end_of_file(&self, _: EndReason) {}
        fn on_error(&self, _: String) {}
    }
    run(60, |dll| {
        let data = tempfile::tempdir().unwrap();
        let bad = Arc::new(Bad(AtomicUsize::new(0)));
        let p = Player::new(PlayerConfig::new(dll, data.path().to_path_buf()), bad.clone()).unwrap();
        p.open(&sample("multi-audio-subs.mkv")).unwrap();
        wait_for(20, "events keep flowing", || bad.0.load(Ordering::SeqCst) > 5);
        p.shutdown();
    });
}

#[test]
fn thumbnails_are_produced_cached_and_cancelled() {
    run(120, |dll| {
        let lib = MpvLib::load(&dll).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let gen_ = Arc::new(ThumbnailGenerator::new(lib, cache.path()).unwrap());
        let video = sample("h264-1080p.mp4");

        let p1 = gen_.thumbnail_at(&video, 12.3).unwrap();
        let bytes = std::fs::read(&p1).unwrap();
        assert_eq!(&bytes[..3], &[0xFF, 0xD8, 0xFF], "not a JPEG");
        assert!(bytes.len() > 500);
        // Same 5 s bucket -> same cached file, no new work.
        let t = Instant::now();
        assert_eq!(gen_.thumbnail_at(&video, 14.9).unwrap(), p1);
        assert!(t.elapsed() < Duration::from_millis(200));
        // Different bucket -> different file.
        let p2 = gen_.thumbnail_at(&video, 25.0).unwrap();
        assert_ne!(p1, p2);
        assert!(p2.is_file());

        // A burst of requests for one file: the last one succeeds, superseded ones are cancelled or done.
        let handles: Vec<_> = [1.0, 6.0, 11.0, 16.0, 21.0]
            .into_iter()
            .map(|s| {
                let (g, v) = (gen_.clone(), video.clone());
                std::thread::spawn(move || {
                    let r = g.thumbnail_at(&v, s);
                    (s, r)
                })
            })
            .collect();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        for (s, r) in &results {
            match r {
                Ok(p) => assert!(p.is_file(), "{s}"),
                Err(CoreError::Cancelled) => {}
                Err(e) => panic!("unexpected error for {s}: {e}"),
            }
        }
        assert!(results.iter().any(|(_, r)| r.is_ok()));

        assert!(matches!(gen_.thumbnail_at(&video, -1.0), Err(CoreError::InvalidArgument(_))));
        assert!(gen_.thumbnail_at(Path::new("Z:/missing.mp4"), 1.0).is_err());
        // A time past the end is clamped by mpv to the last frame; either outcome is acceptable, no panic.
        if let Ok(p) = gen_.thumbnail_at(&video, 5000.0) {
            assert!(p.is_file());
        }
        gen_.shutdown();
        assert!(matches!(gen_.thumbnail_at(&video, 40.0), Err(CoreError::Shutdown)));
    });
}

#[test]
fn seek_precision_frame_step_and_restart_notification() {
    run(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "h264-1080p.mp4");
        let p = &f.player;
        wait_for(10, "first restart", || f.rec.restarts.load(Ordering::SeqCst) > 0);
        p.set_paused(true).unwrap();
        wait_for(10, "paused", || p.state().paused);

        p.seek_absolute_with(10.0, SeekPrecision::Keyframes).unwrap();
        wait_for(10, "keyframe seek", || (p.state().position - 10.0).abs() < 3.0);
        p.seek_absolute_with(12.0, SeekPrecision::Exact).unwrap();
        wait_for(10, "exact seek", || (p.state().position - 12.0).abs() < 0.1);

        // Headless (vo=null) mpv does not reliably report the new time-pos after a frame step, so only
        // the commands and the paused state are checked here; the real position change is verified
        // by the Windows app tests with a real video output.
        p.frame_step().unwrap();
        p.frame_back_step().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(p.state().paused);
        p.shutdown();
    });
}

#[test]
fn folder_position_and_resume_position_are_reported() {
    run(90, |dll| {
        let data = tempfile::tempdir().unwrap();
        let config = |dll: &Path| {
            let mut cfg = PlayerConfig::new(dll.to_path_buf(), data.path().to_path_buf());
            cfg.settings.audio_languages = vec!["en".into()];
            cfg.resume_rules = ResumeRules { min_position: 5.0, end_margin: 3.0, max_fraction: 0.95 };
            cfg
        };
        let rec = Arc::new(Recorder::default());
        let p = Player::new(config(&dll), rec.clone()).unwrap();
        assert_eq!(p.folder_position(), None);
        p.open(&sample("h264-1080p.mp4")).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        let (idx, count) = p.folder_position().expect("playlist after open");
        assert!(count >= 1 && idx < count);
        assert_eq!(rec.loaded.lock().unwrap().last().unwrap().resume_position, None);
        p.seek_absolute(20.0).unwrap();
        wait_for(10, "seek", || (p.state().position - 20.0).abs() < 1.5);
        p.shutdown();
        drop(p);

        // A second player sharing the data dir resumes and says so.
        let rec = Arc::new(Recorder::default());
        let p = Player::new(config(&dll), rec.clone()).unwrap();
        p.open(&sample("h264-1080p.mp4")).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        let r = rec.loaded.lock().unwrap().last().unwrap().resume_position.expect("resume position");
        assert!((r - 20.0).abs() < 2.5, "{r}");
        p.shutdown();
    });
}

#[test]
fn buffered_position_is_reported_while_playing() {
    run(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "h264-1080p.mp4");
        wait_for(15, "buffered > 0", || f.player.state().buffered > 0.5);
        f.player.shutdown();
    });
}

fn settings_of(_f: &Fixture, tweak: impl FnOnce(&mut Settings)) -> Settings {
    let mut s = Settings { audio_languages: vec!["en".into()], subtitle_languages: vec!["it".into()], ..Settings::default() };
    tweak(&mut s);
    s
}

#[test]
fn load_notification_is_prompt_and_ordered() {
    run(90, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "hevc10-hdr10-2160p.mp4");
        wait_for(20, "first restart", || f.rec.restarts.load(Ordering::SeqCst) > 0);
        let log = f.rec.log.lock().unwrap().clone();
        let loaded_at = log.iter().find(|(_, e)| *e == Ev::Loaded).unwrap().0;
        let restart_at = log.iter().find(|(_, e)| *e == Ev::Restarted).unwrap().0;
        assert!(loaded_at <= restart_at, "loaded must come before the first restart: {log:?}");
        // The listener is called right after the core received FILE_LOADED: no mpv call in between.
        let lag = loaded_at.saturating_duration_since(info.loaded_at);
        assert!(lag < Duration::from_millis(50), "listener called {lag:?} after FILE_LOADED");
        assert!(info.duration > 14.0 && info.video_width == 3840 && !info.tracks.is_empty());
        // Track changes are never reported before the file is loaded.
        assert!(log.first().map(|(_, e)| *e) != Some(Ev::TracksChanged), "{log:?}");
        f.player.shutdown();
    });
}

#[test]
fn resume_uses_start_option_without_a_seek() {
    run(120, |dll| {
        let data = tempfile::tempdir().unwrap();
        let config = |dll: &Path| {
            let mut cfg = PlayerConfig::new(dll.to_path_buf(), data.path().to_path_buf());
            cfg.resume_rules = ResumeRules { min_position: 5.0, end_margin: 3.0, max_fraction: 0.95 };
            cfg
        };
        let rec = Arc::new(Recorder::default());
        let p = Player::new(config(&dll), rec.clone()).unwrap();
        p.open(&sample("h264-1080p.mp4")).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        p.seek_absolute(20.0).unwrap();
        wait_for(10, "seek", || (p.state().position - 20.0).abs() < 1.5);
        p.set_paused(true).unwrap();
        p.shutdown();
        drop(p);

        let rec = Arc::new(Recorder::default());
        let p = Player::new(config(&dll), rec.clone()).unwrap();
        p.open(&sample("h264-1080p.mp4")).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        let info = rec.loaded.lock().unwrap()[0].clone();
        let r = info.resume_position.expect("resume position");
        assert!((r - 20.0).abs() < 2.5, "{r}");
        // The position is known at load time, before any time-pos update.
        assert!((p.state().position - r).abs() < 3.0, "state {}", p.state().position);
        // `start=` gives one playback start; a post-load seek would add a second restart.
        wait_for(10, "restart", || rec.restarts.load(Ordering::SeqCst) >= 1);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(rec.restarts.load(Ordering::SeqCst), 1, "a seek happened after loading");
        wait_for(10, "playing from the resume point", || p.state().position > r - 1.0);
        // The stored position survived the start-up (the guard protected it).
        assert!(ResumeStore::load(data.path()).len() == 1);
        p.shutdown();

        // With remember_position off the file starts from the beginning.
        let rec = Arc::new(Recorder::default());
        let mut cfg = config(&dll);
        cfg.settings.remember_position = false;
        let p = Player::new(cfg, rec.clone()).unwrap();
        p.open(&sample("h264-1080p.mp4")).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        assert_eq!(rec.loaded.lock().unwrap()[0].resume_position, None);
        p.shutdown();
    });
}

#[test]
fn update_settings_reapplies_subtitle_choice_on_current_file() {
    run(120, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "multi-audio-subs.mkv");
        let sub = info.tracks.iter().find(|t| t.kind == TrackKind::Subtitle).unwrap().id;
        let ita = info.tracks.iter().find(|t| t.kind == TrackKind::Audio && t.lang.as_deref() == Some("ita")).unwrap().id;
        // English audio, Italian wanted, auto: subtitle on.
        wait_for(10, "ita sub on", || f.player.state().subtitle_track == Some(sub));

        f.player.update_settings(settings_of(&f, |s| s.subtitle_mode = SubtitleMode::Off)).unwrap();
        wait_for(10, "sub off", || f.player.state().subtitle_track.is_none());
        f.player.update_settings(settings_of(&f, |s| s.subtitle_mode = SubtitleMode::Always)).unwrap();
        wait_for(10, "sub on again", || f.player.state().subtitle_track == Some(sub));

        // A manually chosen audio track is kept, and the choice follows it: Italian audio, auto -> no subtitle.
        f.player.select_audio(ita).unwrap();
        wait_for(10, "ita audio", || f.player.state().audio_track == Some(ita));
        f.player.update_settings(settings_of(&f, |s| s.subtitle_mode = SubtitleMode::Auto)).unwrap();
        wait_for(10, "no sub for ita audio", || f.player.state().subtitle_track.is_none());
        assert_eq!(f.player.state().audio_track, Some(ita));

        // hwdec is switched live and playback goes on.
        f.player.update_settings(settings_of(&f, |s| s.hardware_decoding = false)).unwrap();
        let before = f.player.state().position;
        wait_for(10, "still playing", || f.player.state().position > before + 0.3);
        f.player.update_settings(settings_of(&f, |s| s.hardware_decoding = true)).unwrap();

        // The new preferences apply to the next file.
        f.player.update_settings(settings_of(&f, |s| s.audio_languages = vec!["it".into()])).unwrap();
        let info = open_and_wait(&f, "multi-audio-subs.mkv");
        let ita = info.tracks.iter().find(|t| t.kind == TrackKind::Audio && t.lang.as_deref() == Some("ita")).unwrap().id;
        wait_for(10, "next file uses the new audio language", || f.player.state().audio_track == Some(ita));
        f.player.shutdown();
        assert!(matches!(f.player.update_settings(Settings::default()), Err(CoreError::Shutdown)));
    });
}

#[test]
fn update_settings_remember_position_applies_immediately() {
    run(90, |dll| {
        let data = tempfile::tempdir().unwrap();
        let mut cfg = PlayerConfig::new(dll.clone(), data.path().to_path_buf());
        cfg.resume_rules = ResumeRules { min_position: 5.0, end_margin: 3.0, max_fraction: 0.95 };
        let rec = Arc::new(Recorder::default());
        let p = Player::new(cfg, rec.clone()).unwrap();
        let s = Settings { remember_position: false, ..Settings::default() };
        p.update_settings(s).unwrap();
        p.open(&sample("h264-1080p.mp4")).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        p.seek_absolute(20.0).unwrap();
        wait_for(10, "seek", || (p.state().position - 20.0).abs() < 1.5);
        p.set_paused(true).unwrap();
        wait_for(10, "paused", || p.state().paused);
        std::thread::sleep(Duration::from_millis(300));
        assert!(ResumeStore::load(data.path()).is_empty(), "saved although remember_position is off");
        // Turning it on is effective at once: the next pause saves.
        p.update_settings(Settings::default()).unwrap();
        p.set_paused(false).unwrap();
        wait_for(10, "unpaused", || !p.state().paused);
        p.set_paused(true).unwrap();
        wait_for(10, "position stored", || ResumeStore::load(data.path()).len() == 1);
        p.shutdown();
    });
}

#[test]
fn track_list_refresh_after_external_subtitle() {
    run(90, |dll| {
        let f = start(&dll, |c| c.settings.subtitle_mode = SubtitleMode::Off);
        let info = open_and_wait(&f, "h264-1080p.mp4");
        assert!(info.tracks.iter().all(|t| t.kind != TrackKind::Subtitle));
        f.player.add_subtitle_file(&sample("subs.ass")).unwrap();
        wait_for(10, "tracks changed", || {
            f.rec.tracks_changed.lock().unwrap().iter().any(|l| l.iter().any(|t| t.kind == TrackKind::Subtitle && t.external))
        });
        let list = f.rec.tracks_changed.lock().unwrap().iter().find(|l| l.iter().any(|t| t.external)).unwrap().clone();
        let ext = list.iter().find(|t| t.external).unwrap();
        wait_for(10, "the new track is selected", || f.player.state().subtitle_track == Some(ext.id));
        // The notification came after the load one.
        let log = f.rec.log.lock().unwrap().clone();
        let loaded = log.iter().position(|(_, e)| *e == Ev::Loaded).unwrap();
        let changed = log.iter().position(|(_, e)| *e == Ev::TracksChanged).unwrap();
        assert!(loaded < changed, "{log:?}");
        f.player.shutdown();
    });
}

#[test]
fn sidecar_subtitle_is_visible_to_the_track_choice() {
    run(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        std::fs::copy(sample("h264-1080p.mp4"), dir.path().join("movie.mp4")).unwrap();
        std::fs::copy(sample("subs.ass"), dir.path().join("movie.ass")).unwrap();
        let f = start(&dll, |c| c.settings.subtitle_mode = SubtitleMode::Always);
        f.player.open(&dir.path().join("movie.mp4")).unwrap();
        wait_for(20, "loaded", || !f.rec.loaded.lock().unwrap().is_empty());
        let info = f.rec.loaded.lock().unwrap()[0].clone();
        let ext = info.tracks.iter().find(|t| t.kind == TrackKind::Subtitle && t.external).expect("sidecar in MediaInfo").id;
        wait_for(10, "sidecar selected", || f.player.state().subtitle_track == Some(ext));
        f.player.shutdown();
    });
}

/// Render API mode without a renderer attached: mpv holds the video output back but the demuxer
/// still opens the file, so `FileLoaded` (with duration and tracks) is reported.
#[test]
fn render_mode_loads_file_without_renderer() {
    run(60, |dll| {
        let f = start(&dll, |c| c.render_api = true);
        let info = open_and_wait(&f, "h264-1080p.mp4");
        assert!((info.duration - 30.0).abs() < 1.0, "duration {}", info.duration);
        // Drawing and attaching need a renderer / the right config.
        assert!(matches!(f.player.render_frame(0, 64, 64, false), Err(CoreError::InvalidArgument(_))));
        f.player.detach_renderer();
        f.player.report_swap();
        f.player.shutdown();
    });
}

struct NoopHost;
impl RenderHost for NoopHost {
    fn get_proc_address(&self, _name: String) -> u64 {
        0
    }
    fn on_frame_ready(&self) {}
}

#[test]
fn renderer_needs_render_api_mode() {
    run(30, |dll| {
        let f = start(&dll, |_| {});
        assert!(matches!(f.player.attach_gl_renderer(Arc::new(NoopHost)), Err(CoreError::InvalidArgument(_))));
        f.player.shutdown();
    });
}

#[cfg(target_os = "macos")]
mod gl {
    //! Offscreen OpenGL context through CGL (test-only FFI), used to drive the real render API.
    use super::*;
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::sync::atomic::AtomicBool;

    #[link(name = "OpenGL", kind = "framework")]
    unsafe extern "C" {
        fn CGLChoosePixelFormat(attribs: *const c_int, pix: *mut *mut c_void, npix: *mut c_int) -> c_int;
        fn CGLCreateContext(pix: *mut c_void, share: *mut c_void, ctx: *mut *mut c_void) -> c_int;
        fn CGLSetCurrentContext(ctx: *mut c_void) -> c_int;
        fn CGLDestroyContext(ctx: *mut c_void) -> c_int;
        fn CGLDestroyPixelFormat(pix: *mut c_void) -> c_int;
        fn glGenFramebuffers(n: i32, ids: *mut u32);
        fn glBindFramebuffer(target: u32, id: u32);
        fn glGenTextures(n: i32, ids: *mut u32);
        fn glBindTexture(target: u32, id: u32);
        fn glTexImage2D(t: u32, level: i32, internal: i32, w: i32, h: i32, border: i32, fmt: u32, ty: u32, data: *const c_void);
        fn glFramebufferTexture2D(target: u32, attachment: u32, textarget: u32, tex: u32, level: i32);
        fn glCheckFramebufferStatus(target: u32) -> u32;
        fn glReadPixels(x: i32, y: i32, w: i32, h: i32, fmt: u32, ty: u32, data: *mut c_void);
        fn glFinish();
        fn glClearColor(r: f32, g: f32, b: f32, a: f32);
        fn glClear(mask: u32);
    }
    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    const GL_FRAMEBUFFER: u32 = 0x8D40;
    const GL_TEXTURE_2D: u32 = 0x0DE1;
    const GL_RGBA: u32 = 0x1908;
    const GL_UNSIGNED_BYTE: u32 = 0x1401;
    const GL_COLOR_ATTACHMENT0: u32 = 0x8CE0;
    const GL_COLOR_BUFFER_BIT: u32 = 0x4000;
    const GL_FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
    const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;

    struct Host {
        ready: AtomicBool,
        calls: AtomicUsize,
    }
    impl RenderHost for Host {
        fn get_proc_address(&self, name: String) -> u64 {
            let Ok(c) = CString::new(name) else { return 0 };
            // SAFETY: `c` is a valid C string; RTLD_DEFAULT searches the loaded images.
            unsafe { dlsym(RTLD_DEFAULT, c.as_ptr()) as u64 }
        }
        fn on_frame_ready(&self) {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.ready.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn renders_a_frame_into_an_offscreen_fbo_and_detaches_cleanly() {
        run(90, |dll| {
            // kCGLPFAOpenGLProfile (99) = kCGLOGLPVersion_3_2_Core, kCGLPFAAccelerated (73), end.
            let attribs: [c_int; 5] = [99, 0x3200, 73, 0, 0];
            let (mut pix, mut n, mut ctx) = (std::ptr::null_mut(), 0, std::ptr::null_mut());
            // SAFETY: plain CGL calls with valid out-pointers; the context is made current on this
            // thread only and destroyed at the end.
            unsafe {
                if CGLChoosePixelFormat(attribs.as_ptr(), &mut pix, &mut n) != 0 || pix.is_null() {
                    eprintln!("SKIPPED: no OpenGL pixel format (headless machine?)");
                    return;
                }
                assert_eq!(CGLCreateContext(pix, std::ptr::null_mut(), &mut ctx), 0, "CGLCreateContext");
                CGLDestroyPixelFormat(pix);
                assert_eq!(CGLSetCurrentContext(ctx), 0);
            }
            let (w, h) = (640, 360);
            let (mut fbo, mut tex) = (0u32, 0u32);
            // SAFETY: GL context is current; out-pointers are valid; null texture data is allowed.
            unsafe {
                glGenTextures(1, &mut tex);
                glBindTexture(GL_TEXTURE_2D, tex);
                glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA as i32, w, h, 0, GL_RGBA, GL_UNSIGNED_BYTE, std::ptr::null());
                glGenFramebuffers(1, &mut fbo);
                glBindFramebuffer(GL_FRAMEBUFFER, fbo);
                glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, tex, 0);
                assert_eq!(glCheckFramebufferStatus(GL_FRAMEBUFFER), GL_FRAMEBUFFER_COMPLETE);
            }

            let f = start(&dll, |c| c.render_api = true);
            let host = Arc::new(Host { ready: AtomicBool::new(false), calls: AtomicUsize::new(0) });
            f.player.attach_gl_renderer(host.clone()).expect("attach");
            assert!(f.player.attach_gl_renderer(host.clone()).is_err(), "second attach must fail");
            open_and_wait(&f, "h264-1080p.mp4");

            let mut drawn = false;
            let end = Instant::now() + Duration::from_secs(20);
            while Instant::now() < end && !drawn {
                if host.ready.swap(false, Ordering::SeqCst) {
                    drawn = f.player.render_frame(fbo as i32, w, h, true).expect("render");
                    if drawn {
                        f.player.report_swap();
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(drawn, "no frame was drawn");
            assert!(host.calls.load(Ordering::SeqCst) > 0);
            let mut px = vec![0u8; (w * h * 4) as usize];
            // SAFETY: `px` holds w*h RGBA bytes; the FBO is bound and complete.
            unsafe {
                glFinish();
                glBindFramebuffer(GL_FRAMEBUFFER, fbo);
                glReadPixels(0, 0, w, h, GL_RGBA, GL_UNSIGNED_BYTE, px.as_mut_ptr().cast());
            }
            assert!(px.iter().any(|b| *b != 0), "framebuffer is still empty");

            // A second render with no new frame must still draw (mpv redraws the last frame):
            // clear the FBO to a known colour, render again, the colour must be gone.
            // SAFETY: the FBO is bound and complete; `px` holds w*h RGBA bytes.
            unsafe {
                glClearColor(1.0, 0.0, 1.0, 1.0);
                glClear(GL_COLOR_BUFFER_BIT);
            }
            let again = f.player.render_frame(fbo as i32, w, h, true).expect("redraw");
            let mut px2 = vec![0u8; (w * h * 4) as usize];
            // SAFETY: as above.
            unsafe {
                glFinish();
                glBindFramebuffer(GL_FRAMEBUFFER, fbo);
                glReadPixels(0, 0, w, h, GL_RGBA, GL_UNSIGNED_BYTE, px2.as_mut_ptr().cast());
            }
            let magenta = (0..px2.len() / 4).filter(|i| px2[i * 4] == 255 && px2[i * 4 + 1] == 0 && px2[i * 4 + 2] == 255).count();
            assert!(magenta < px2.len() / 4 / 2, "redraw without a new frame left the cleared colour ({again})");

            f.player.detach_renderer();
            let calls = host.calls.load(Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(host.calls.load(Ordering::SeqCst), calls, "host called after detach");
            assert!(matches!(f.player.render_frame(fbo as i32, w, h, true), Err(CoreError::InvalidArgument(_))));
            let t = Instant::now();
            f.player.shutdown();
            assert!(t.elapsed() < Duration::from_secs(10), "shutdown took {:?}", t.elapsed());
            // SAFETY: the context was created above and nothing uses it any more.
            unsafe {
                CGLSetCurrentContext(std::ptr::null_mut());
                CGLDestroyContext(ctx);
            }
        });
    }
}
