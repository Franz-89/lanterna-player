//! Exercises the Swift-facing API from Rust, with a Rust implementation of the foreign listener.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use lanterna_ffi::*;

fn mpv_path() -> Option<String> {
    let p = std::env::var("LANTERNA_MPV_DLL")
        .unwrap_or_else(|_| "/opt/homebrew/lib/libmpv.2.dylib".into());
    if Path::new(&p).exists() {
        Some(p)
    } else {
        eprintln!("skipping: libmpv not found at {p} (set LANTERNA_MPV_DLL)");
        None
    }
}

fn sample(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

#[derive(Default)]
struct Events {
    loaded: Vec<MediaInfo>,
    ends: Vec<EndReason>,
    errors: Vec<String>,
    states: Vec<PlaybackState>,
    projections: Vec<Projection>,
}

#[derive(Default)]
struct Recorder {
    ev: Mutex<Events>,
    cv: Condvar,
}

impl Recorder {
    fn wait<F: Fn(&Events) -> bool>(&self, what: &str, f: F) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut g = self.ev.lock().unwrap();
        while !f(&g) {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "timed out waiting for {what}");
            g = self.cv.wait_timeout(g, left).unwrap().0;
        }
    }

    /// Opens the sample `name` on `player` and waits until the file is reported loaded.
    fn open_and_wait(&self, player: &Player, name: &str) {
        player.open(sample(name)).unwrap();
        self.wait("file loaded", |e| !e.loaded.is_empty());
    }
}

impl PlayerListener for Recorder {
    fn on_state_changed(&self, state: PlaybackState) {
        self.ev.lock().unwrap().states.push(state);
        self.cv.notify_all();
    }
    fn on_file_loaded(&self, info: MediaInfo) {
        self.ev.lock().unwrap().loaded.push(info);
        self.cv.notify_all();
    }
    fn on_end_of_file(&self, reason: EndReason) {
        self.ev.lock().unwrap().ends.push(reason);
        self.cv.notify_all();
    }
    fn on_error(&self, message: String) {
        self.ev.lock().unwrap().errors.push(message);
        self.cv.notify_all();
    }
    fn on_address_error(&self, message: String) {
        self.ev.lock().unwrap().errors.push(message);
        self.cv.notify_all();
    }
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
    fn on_projection_changed(&self, projection: Projection) {
        self.ev.lock().unwrap().projections.push(projection);
        self.cv.notify_all();
    }
}

fn make(mpv: &str, dir: &Path, rec: &Arc<Recorder>) -> Arc<Player> {
    let mut settings = load_settings(dir.to_string_lossy().into_owned(), None).unwrap();
    settings.remember_position = false;
    Player::new(
        mpv.to_string(),
        dir.to_string_lossy().into_owned(),
        false,
        vec![MpvOption {
            key: "ao".into(),
            value: "null".into(),
        }],
        settings,
        rec.clone(),
        None,
    )
    .unwrap()
}

#[test]
fn opens_file_and_converts_media_info() {
    let Some(mpv) = mpv_path() else { return };
    let dir = tempfile::tempdir().unwrap();
    let rec = Arc::new(Recorder::default());
    let player = make(&mpv, dir.path(), &rec);
    rec.open_and_wait(&player, "h264-1080p.mp4");
    {
        let e = rec.ev.lock().unwrap();
        let info = &e.loaded[0];
        assert!(info.duration > 1.0, "duration {}", info.duration);
        assert_eq!((info.video_width, info.video_height), (1920, 1080));
        assert!(info.tracks.iter().any(|t| t.kind == TrackKind::Video));
    }
    player.shutdown();
    player.shutdown();
}

#[test]
fn multi_track_file_reports_tracks() {
    let Some(mpv) = mpv_path() else { return };
    let dir = tempfile::tempdir().unwrap();
    let rec = Arc::new(Recorder::default());
    let player = make(&mpv, dir.path(), &rec);
    rec.open_and_wait(&player, "multi-audio-subs.mkv");
    {
        let e = rec.ev.lock().unwrap();
        let tracks = &e.loaded[0].tracks;
        let count = |k: TrackKind| tracks.iter().filter(|t| t.kind == k).count();
        assert!(count(TrackKind::Audio) >= 2, "{tracks:?}");
        assert!(count(TrackKind::Subtitle) >= 1, "{tracks:?}");
    }
    player.shutdown();
}

#[test]
fn pause_and_seek_are_reflected_in_state() {
    let Some(mpv) = mpv_path() else { return };
    let dir = tempfile::tempdir().unwrap();
    let rec = Arc::new(Recorder::default());
    let player = make(&mpv, dir.path(), &rec);
    rec.open_and_wait(&player, "h264-1080p.mp4");
    player.set_paused(true).unwrap();
    rec.wait("paused", |e| e.states.last().is_some_and(|s| s.paused));
    assert!(player.state().paused);
    player
        .seek_absolute_with(1.0, SeekPrecision::Exact)
        .unwrap();
    rec.wait("seek", |e| {
        e.states
            .last()
            .is_some_and(|s| (s.position - 1.0).abs() < 0.2)
    });
    player.set_paused(false).unwrap();
    rec.wait("resumed", |e| e.states.last().is_some_and(|s| !s.paused));
    player.shutdown();
}

#[test]
fn truncated_file_does_not_load_cleanly() {
    let Some(mpv) = mpv_path() else { return };
    let dir = tempfile::tempdir().unwrap();
    let rec = Arc::new(Recorder::default());
    let player = make(&mpv, dir.path(), &rec);
    // Either open() fails with a mapped error, or the failure arrives through the listener.
    match player.open(sample("truncated.mp4")) {
        Err(e) => assert!(!e.to_string().is_empty()),
        Ok(()) => rec.wait("error or end", |e| {
            !e.errors.is_empty() || e.ends.contains(&EndReason::Error)
        }),
    }
    player.shutdown();
}

#[test]
fn update_settings_applies_live() {
    let Some(mpv) = mpv_path() else { return };
    let dir = tempfile::tempdir().unwrap();
    let rec = Arc::new(Recorder::default());
    let player = make(&mpv, dir.path(), &rec);
    let mut s = load_settings(dir.path().to_string_lossy().into_owned(), None).unwrap();
    s.hardware_decoding = false;
    s.subtitle_mode = SubtitleMode::Always;
    s.volume = 35;
    player.update_settings(s).unwrap();
    rec.open_and_wait(&player, "h264-1080p.mp4");
    player.shutdown();
}

#[test]
fn errors_are_mapped() {
    let dir = tempfile::tempdir().unwrap();
    let rec = Arc::new(Recorder::default());
    let err = Player::new(
        "/nonexistent/libmpv.dylib".into(),
        dir.path().to_string_lossy().into_owned(),
        false,
        vec![],
        load_settings(dir.path().to_string_lossy().into_owned(), None).unwrap(),
        rec,
        None,
    );
    assert!(matches!(err, Err(LanternaError::LibraryLoad { .. })));

    let Some(mpv) = mpv_path() else { return };
    let rec = Arc::new(Recorder::default());
    let player = make(&mpv, dir.path(), &rec);
    player.shutdown();
    assert!(matches!(
        player.toggle_pause(),
        Err(LanternaError::Shutdown)
    ));
}

#[test]
fn render_api_requires_a_player_with_render_api() {
    let Some(mpv) = mpv_path() else { return };
    struct NoHost;
    impl RenderHost for NoHost {
        fn get_proc_address(&self, _: String) -> u64 {
            0
        }
        fn on_frame_ready(&self) {}
        fn save_still(&self, _: Still, _: String) -> bool {
            false
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let rec = Arc::new(Recorder::default());
    let player = make(&mpv, dir.path(), &rec);
    assert!(matches!(
        player.attach_gl_renderer(Arc::new(NoHost)),
        Err(LanternaError::InvalidArgument { .. })
    ));
    player.shutdown();
}

#[test]
fn thumbnail_generator_produces_a_file() {
    let Some(mpv) = mpv_path() else { return };
    let dir = tempfile::tempdir().unwrap();
    let generator =
        ThumbnailGenerator::new(mpv, dir.path().to_string_lossy().into_owned()).unwrap();
    let thumb = generator
        .thumbnail_at(sample("h264-1080p.mp4"), 1.0)
        .unwrap();
    assert!(Path::new(&thumb).exists(), "{thumb}");
    generator.shutdown();
}

#[test]
fn settings_round_trip_through_mirror_types() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_string_lossy().into_owned();
    let mut s = load_settings(d.clone(), None).unwrap();
    s.audio_languages = vec!["it".into(), "en".into()];
    s.subtitle_mode = SubtitleMode::Always;
    s.volume = 42;
    s.seek_step_secs = 10;
    s.auto_update = Some(false);
    s.ui_language = Some("pt-BR".into());
    s.window_size = WindowSize::Double;
    s.window = Some(WindowGeometry {
        x: 10,
        y: 20,
        width: 800,
        height: 600,
        maximized: true,
    });
    save_settings(s.clone(), d.clone()).unwrap();
    assert_eq!(load_settings(d, None).unwrap(), s);
    assert!(!default_dirs().config_dir.is_empty());
}

#[test]
fn the_mirror_carries_the_automatic_translation_settings() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_string_lossy().into_owned();
    let mut s = load_settings(d.clone(), None).unwrap();
    assert!(
        !s.translate_auto && !s.translate_never_ask,
        "both start off"
    );
    s.translate_auto = true;
    s.translate_never_ask = true;
    save_settings(s, d.clone()).unwrap();
    let again = load_settings(d.clone(), None).unwrap();
    assert!(again.translate_auto && again.translate_never_ask);
    let mut off = again;
    off.translate_auto = false;
    save_settings(off, d.clone()).unwrap();
    let last = load_settings(d, None).unwrap();
    assert!(
        !last.translate_auto && last.translate_never_ask,
        "each one is saved on its own"
    );
}

#[test]
fn the_language_of_the_transcript_is_saved_and_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_string_lossy().into_owned();
    let mut s = load_settings(d.clone(), None).unwrap();
    assert_eq!(s.transcript_language, None);
    s.transcript_language = Some("it".into());
    save_settings(s, d.clone()).unwrap();
    let again = load_settings(d, None).unwrap();
    assert_eq!(again.transcript_language.as_deref(), Some("it"));
}

#[test]
fn saving_keeps_the_core_settings_the_mirror_does_not_carry() {
    use lanterna_core as lc;
    let dir = tempfile::tempdir().unwrap();
    let stored = lc::Settings {
        cast_quality: lc::cast::Quality::P720,
        level_horizon: true,
        speech_language: Some("it".into()),
        translate_never_ask: true,
        ..lc::Settings::default()
    };
    stored.save(dir.path()).unwrap();
    let d = dir.path().to_string_lossy().into_owned();
    let mut s: Settings = lc::Settings::load(dir.path()).unwrap().into();
    s.volume = 77;
    s.subtitle_scale = SubtitleSize::Large;
    s.subtitle_background = true;
    s.remember_recent = false;
    s.clearer_dialogue = true;
    s.audio_passthrough = true;
    s.audio_device = Some("coreaudio/speakers".into());
    save_settings(s.clone(), d.clone()).unwrap();
    let after = lc::Settings::load(dir.path()).unwrap();
    assert_eq!(after.cast_quality, lc::cast::Quality::P720);
    assert!(after.level_horizon);
    assert_eq!(after.speech_language.as_deref(), Some("it"));
    assert!(after.translate_never_ask);
    assert_eq!(after.volume, 77);
    assert_eq!(after.subtitle_scale, lc::SubtitleSize::Large);
    assert!(
        after.subtitle_background
            && !after.remember_recent
            && after.clearer_dialogue
            && after.audio_passthrough
    );
    assert_eq!(after.audio_device.as_deref(), Some("coreaudio/speakers"));
    // A fresh process (no settings loaded yet) saving over an existing file keeps the other fields too.
    assert_eq!(load_settings(d, None).unwrap(), s);
}

#[test]
fn recent_history_records_orders_and_clears() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_string_lossy().into_owned();
    let (a, b) = (sample("h264-1080p.mp4"), sample("multi-audio-subs.mkv"));
    let history = RecentHistory::new(d.clone());
    if !Path::new(&a).exists() || !Path::new(&b).exists() {
        eprintln!("skipping: samples missing");
        return;
    }
    history.touch(a.clone(), 12.0, 60.0).unwrap();
    history.touch(b.clone(), 0.0, 30.0).unwrap();
    history.touch(a.clone(), 20.0, 60.0).unwrap();
    let entries = history.entries();
    assert_eq!(entries.len(), 2);
    assert_eq!(
        (entries[0].path.as_str(), entries[0].position),
        (a.as_str(), 20.0)
    );
    assert_eq!(entries[1].path, b);
    assert_eq!(RecentHistory::new(d.clone()).entries().len(), 2);
    history.clear().unwrap();
    assert!(RecentHistory::new(d).entries().is_empty());
    assert!(resume_end_margin() > 0.0);
}

#[test]
fn format_helpers_expose_the_core_kinds() {
    assert_eq!(
        media_kind_of_path("/x/clip.MP4".into()),
        Some(MediaKind::Video)
    );
    assert_eq!(
        media_kind_of_path("/x/song.mp3".into()),
        Some(MediaKind::Audio)
    );
    assert_eq!(
        media_kind_of_path("/x/photo.JPG".into()),
        Some(MediaKind::Image)
    );
    assert_eq!(media_kind_of_path("/x/notes.txt".into()), None);
}

#[test]
fn initial_view_comes_from_the_projection() {
    let flat = Projection {
        kind: ProjectionKind::Flat,
        stereo: StereoLayout::Mono,
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        center_h: 0.0,
        center_v: 0.0,
        coverage_h: 360.0,
        coverage_v: 180.0,
        source: ProjectionSource::None,
        lenses: None,
        eac: None,
        level: None,
    };
    assert_eq!(
        initial_view(flat.clone()),
        ViewState {
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            fov: 90.0
        }
    );
    let turned = Projection {
        kind: ProjectionKind::Equirectangular,
        yaw: 270.0,
        pitch: 10.0,
        ..flat
    };
    let v = initial_view(turned);
    assert_eq!(
        (v.yaw, v.pitch, v.fov),
        (-90.0, 10.0, 90.0),
        "yaw wrapped to -180..180"
    );
}

#[test]
fn subtitle_bottom_inset_moves_sub_pos() {
    let Some(mpv) = mpv_path() else { return };
    let dir = tempfile::tempdir().unwrap();
    let rec = Arc::new(Recorder::default());
    let player = make(&mpv, dir.path(), &rec);
    rec.open_and_wait(&player, "multi-audio-subs.mkv");
    let sub_pos = || {
        player
            .mpv_property("sub-pos".into())
            .unwrap()
            .parse::<f64>()
            .unwrap()
    };
    player.set_subtitle_bottom_inset(Some(168), 1200).unwrap();
    assert!(sub_pos() < 99.0, "sub-pos {}", sub_pos());
    player.set_subtitle_bottom_inset(None, 1200).unwrap();
    assert_eq!(sub_pos(), 100.0);
    player.shutdown();
}

#[test]
fn view_and_projection_api_on_a_360_file() {
    let Some(mpv) = mpv_path() else { return };
    let dir = tempfile::tempdir().unwrap();
    let rec = Arc::new(Recorder::default());
    let player = make(&mpv, dir.path(), &rec);
    rec.open_and_wait(&player, "360-equirect-mono.mp4");
    {
        let e = rec.ev.lock().unwrap();
        let p = e.loaded[0].projection.clone();
        assert_eq!(p.kind, ProjectionKind::Equirectangular);
        assert_eq!(p.source, ProjectionSource::Metadata);
        assert_eq!(p.stereo, StereoLayout::Mono);
    }
    assert_eq!(player.projection().kind, ProjectionKind::Equirectangular);
    assert_eq!(player.view().fov, 90.0);

    player.set_view(30.0, 10.0, 60.0).unwrap();
    let v = player.view();
    assert_eq!((v.yaw, v.pitch, v.fov), (30.0, 10.0, 60.0));
    player.rotate_view(200.0, 100.0).unwrap();
    let v = player.view();
    assert_eq!(
        (v.yaw, v.pitch),
        (-130.0, 90.0),
        "yaw wraps, pitch stops at the pole"
    );
    player.zoom_view(2.0).unwrap();
    assert_eq!(player.view().fov, 30.0, "clamped to the narrowest field");
    assert!(player.zoom_view(0.0).is_err());
    assert!(player.set_view(f64::NAN, 0.0, 90.0).is_err());
    player.reset_view().unwrap();
    assert_eq!(player.view(), initial_view(player.projection()));

    // A manual choice is reported to the listener, and `None` goes back to the file.
    player
        .set_projection(Some(ProjectionOverride::Flat))
        .unwrap();
    rec.wait("projection change", |e| !e.projections.is_empty());
    assert_eq!(
        rec.ev.lock().unwrap().projections[0].kind,
        ProjectionKind::Flat
    );
    assert_eq!(player.projection().source, ProjectionSource::Override);
    player.set_projection(None).unwrap();
    rec.wait("projection back", |e| e.projections.len() >= 2);
    assert_eq!(player.projection().kind, ProjectionKind::Equirectangular);
    player.shutdown();
}

#[test]
fn first_run_languages_follow_the_given_language() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_string_lossy().into_owned();
    let s = load_settings(d.clone(), Some("it-IT".into())).unwrap();
    assert_eq!(s.audio_languages, vec!["it".to_string(), "en".to_string()]);
    assert_eq!(
        s.subtitle_languages,
        vec!["it".to_string(), "en".to_string()]
    );
    // The file now exists: a later load with another language keeps what was saved.
    let again = load_settings(d, Some("fr-FR".into())).unwrap();
    assert_eq!(again.audio_languages, s.audio_languages);
}

fn playing(path: &str, position: f64, duration: f64) -> PlaybackState {
    PlaybackState {
        path: Some(path.into()),
        position,
        duration,
        paused: false,
        volume: 100.0,
        muted: false,
        speed: 1.0,
        audio_passthrough: false,
        address_seekable: false,
        address_preview: false,
        audio_track: None,
        subtitle_track: None,
        secondary_subtitle_track: None,
        eof_reached: false,
        buffering: false,
        buffered: 0.0,
        slideshow: false,
        motion: false,
    }
}

#[test]
fn recent_tracking_leaves_no_entry_for_a_picture() {
    let t = RecentTracking::new();
    let out = t.loaded(
        "/p/photo.jpg".into(),
        MediaKind::Image,
        0.0,
        None,
        true,
        1.0,
    );
    assert_eq!(out.current, None);
    assert_eq!(out.previous, None);
    assert_eq!(t.finish(), None);
}

#[test]
fn a_picture_after_a_video_still_saves_the_videos_last_position() {
    let t = RecentTracking::new();
    let first = t.loaded("/p/a.mp4".into(), MediaKind::Video, 100.0, None, true, 0.0);
    assert_eq!(first.current.map(|c| c.path), Some("/p/a.mp4".into()));
    assert_eq!(t.track(playing("/p/a.mp4", 42.0, 100.0), 1.0), None);
    let out = t.loaded(
        "/p/photo.jpg".into(),
        MediaKind::Image,
        0.0,
        None,
        true,
        2.0,
    );
    let previous = out.previous.expect("the video is saved");
    assert_eq!(
        (previous.path.as_str(), previous.position),
        ("/p/a.mp4", 42.0)
    );
    assert_eq!(out.current, None);
    // Nothing is tracked any more: the picture's state saves nothing, even after a long time.
    assert_eq!(t.track(playing("/p/photo.jpg", 0.0, 0.0), 500.0), None);
}

#[test]
fn recent_tracking_saves_every_thirty_seconds_and_continues_a_row() {
    let t = RecentTracking::new();
    t.continue_from("/p/a.mp4".into(), Some(30.0));
    let out = t.loaded("/p/a.mp4".into(), MediaKind::Video, 100.0, None, true, 0.0);
    assert_eq!(out.seek_to, Some(30.0));
    assert_eq!(t.track(playing("/p/a.mp4", 31.0, 100.0), 29.0), None);
    let due = t
        .track(playing("/p/a.mp4", 60.0, 100.0), 31.0)
        .expect("due");
    assert_eq!(due.position, 60.0);
    assert_eq!(t.finish().map(|p| p.position), Some(60.0));
}
