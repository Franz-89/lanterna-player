//! Integration tests against the real libmpv. Skipped (with a message) when the DLL is missing.
//! Every test runs under a timeout and tests are serialised so timing stays predictable.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lanterna_core::mpv::{Mpv, MpvLib, MpvNode};
use lanterna_core::{
    CoreError, EndReason, MediaInfo, MediaKind, PlaybackState, Player, PlayerConfig, PlayerListener, Projection, ProjectionKind,
    ProjectionOverride, ProjectionSource, RenderHost, ResumeRules, ResumeStore, SeekPrecision, Settings, StereoLayout, SubtitleMode,
    SubtitleSize,
    ThumbnailGenerator, Track, TrackKind, ViewState,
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
    projections: Mutex<Vec<Projection>>,
    slow_notices: AtomicUsize,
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
    fn on_projection_changed(&self, projection: Projection) {
        self.projections.lock().unwrap().push(projection);
    }
    fn on_slow_playback(&self) {
        self.slow_notices.fetch_add(1, Ordering::SeqCst);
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
fn bundled_libmpv_has_the_declared_demuxers_and_decoders() {
    run(30, |dll| {
        let mpv = Mpv::new(MpvLib::load(&dll).unwrap(), &[]).unwrap();
        let demuxers = mpv.get_property_node("demuxer-lavf-list").unwrap();
        let demuxers: std::collections::HashSet<_> = demuxers.as_array().unwrap().iter()
            .filter_map(MpvNode::as_str).flat_map(|names| names.split(',')).collect();
        let decoders = mpv.get_property_node("decoder-list").unwrap();
        let decoders: std::collections::HashSet<_> = decoders.as_array().unwrap().iter()
            .filter_map(|decoder| decoder.get("codec").and_then(MpvNode::as_str)).collect();
        // FFmpeg calls the Shorten demuxer `shn` and the MPEG program-stream demuxer `mpeg`.
        let expected_demuxers = [
            "matroska", "mov", "mp3", "aac", "flac", "wav", "w64", "aiff", "caf", "au", "ogg", "asf", "ape", "wv",
            "tta", "tak", "mpc8", "shn", "ac3", "eac3", "dts", "truehd", "mlp", "mpeg", "mpegts", "amr", "rm",
            "dsf", "iff", "wtv", "ivf", "nut", "yuv4mpegpipe", "avi", "bink", "flv", "mxf", "dv", "m4v", "mpegvideo",
            "dhav", "nsv", "nuv", "gxf", "dtshd", "gsm", "voc", "vqf",
        ];
        let expected_decoders = [
            "mp3", "aac", "flac", "opus", "vorbis", "wmav2", "ape", "wavpack", "tta", "tak", "musepack8", "shorten",
            "ac3", "eac3", "dts", "truehd", "mlp", "mp2", "amr_nb", "amr_wb", "cook", "dsd_lsbf", "dsd_msbf", "speex",
            "alac", "pcm_s16le", "h264", "hevc", "av1", "vp9", "mpeg2video", "mpeg4", "wmv3", "vc1", "binkvideo",
            "amv", "rv40", "dvvideo", "theora", "mp1", "jpeg2000", "gsm", "twinvq", "pcm_u8",
        ];
        let missing_demuxers: Vec<_> = expected_demuxers.into_iter().filter(|name| !demuxers.contains(name)).collect();
        let missing_decoders: Vec<_> = expected_decoders.into_iter().filter(|name| !decoders.contains(name)).collect();
        assert!(missing_demuxers.is_empty() && missing_decoders.is_empty(),
            "missing demuxers: {missing_demuxers:?}; missing decoders: {missing_decoders:?}");
    });
}

#[test]
fn open_reports_file_loaded_and_duration() {
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "h264-1080p.mp4");
        assert!((info.duration - 30.0).abs() < 1.0, "duration {}", info.duration);
        assert_eq!((info.video_width, info.video_height), (1920, 1080));
        assert_eq!(info.kind, MediaKind::Video);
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
fn file_preferences_restore_with_position_memory_off() {
    run(60, |dll| {
        let media = "multi-audio-subs.mkv";
        if !sample_or_skip(media) {
            return;
        }
        let f = start(&dll, |c| {
            c.settings.remember_position = false;
            c.settings.subtitle_mode = SubtitleMode::Always;
        });
        let info = open_and_wait(&f, media);
        let ita = info.tracks.iter().find(|t| t.kind == TrackKind::Audio && t.lang.as_deref() == Some("ita")).unwrap().id;
        f.player.select_audio(ita).unwrap();
        f.player.select_subtitle(None).unwrap();
        f.player.set_subtitle_delay(-0.25).unwrap();
        f.player.set_audio_delay(0.125).unwrap();
        assert!(f.player.set_rotation(45).is_err());
        f.player.set_rotation(90).unwrap();
        let prefs = f.player.file_preferences();
        assert_eq!(prefs.sub_delay, Some(-0.25));
        assert_eq!(prefs.audio_delay, Some(0.125));
        assert_eq!(prefs.rotation, Some(90));
        assert!(ResumeStore::load(f.data.path()).is_empty());
        f.player.shutdown();
        assert_eq!(ResumeStore::load(f.data.path()).preferences(&sample(media)), prefs);

        let mut cfg = PlayerConfig::new(dll, f.data.path().to_path_buf());
        cfg.settings.audio_languages = vec!["en".into()];
        cfg.settings.remember_position = false;
        cfg.settings.subtitle_mode = SubtitleMode::Always;
        let rec = Arc::new(Recorder::default());
        let p = Player::new(cfg, rec.clone()).unwrap();
        let delay = |name| p.mpv_property(name).unwrap().parse::<f64>().unwrap();
        p.open(&sample(media)).unwrap();
        wait_for(20, "file loaded", || rec.loaded.lock().unwrap().len() == 1);
        assert_eq!(rec.loaded.lock().unwrap()[0].resume_position, None);
        assert_eq!(rec.loaded.lock().unwrap()[0].video_rotation, 90);
        assert_eq!(p.state().audio_track, Some(ita));
        assert_eq!(p.state().subtitle_track, None);
        assert_eq!(delay("sub-delay"), -0.25);
        assert_eq!(delay("audio-delay"), 0.125);
        assert_eq!(p.mpv_property("video-rotate").unwrap(), "90");
        p.set_rotation(0).unwrap();
        assert_eq!(p.file_preferences().rotation, None);
        p.open(&sample("h264-1080p.mp4")).unwrap();
        wait_for(20, "different file loaded", || rec.loaded.lock().unwrap().len() == 2);
        assert_eq!(delay("sub-delay"), 0.0);
        assert_eq!(delay("audio-delay"), 0.0);
        assert_eq!(p.mpv_property("video-rotate").unwrap(), "0");
        assert_eq!(ResumeStore::load(f.data.path()).preferences(&sample(media)).rotation, None);
        p.shutdown();
    });
}

#[test]
fn video_rotation_includes_the_files_own_rotation_metadata() {
    // Room for the load and the first frame (each may take up to 20 s on a busy machine).
    run(60, |dll| {
        let media = "rotated-90.mp4";
        if !sample_or_skip(media) {
            return;
        }
        let f = start(&dll, |c| c.settings.remember_position = false);
        let info = open_and_wait(&f, media);
        // The decoder reports the rotation from its first frame on, which can come after the load
        // event on a busy machine.
        wait_for(20, "first decoded frame", || f.player.mpv_property("video-dec-params/rotate").is_ok());
        let source = f.player.source_rotation().unwrap();
        assert!(matches!(source, 90 | 270), "source rotation {source}");
        assert_eq!(info.video_rotation, source);
        f.player.shutdown();
    });
}

#[test]
fn playback_settings_apply_at_startup_and_update_live() {
    run(30, |dll| {
        let f = start(&dll, |c| {
            c.settings.subtitle_scale = SubtitleSize::Large;
            c.settings.subtitle_background = true;
            c.settings.audio_device = Some("null/test-device".into());
            c.settings.clearer_dialogue = true;
            c.mpv_options.push(("af".into(), "@other:volume=0.5".into()));
        });
        let property = |name| f.player.mpv_property(name).unwrap();
        assert_eq!(property("sub-scale").parse::<f64>().unwrap(), 1.25);
        assert_eq!(property("sub-border-style"), "background-box");
        assert_eq!(property("sub-ass-override"), "scale");
        assert_eq!(property("audio-device"), "null/test-device");
        assert!(property("af").contains("@other"));
        assert!(property("af").contains("@lanterna-dialogue"));

        f.player.update_settings(Settings::default()).unwrap();
        assert_eq!(property("sub-scale").parse::<f64>().unwrap(), 1.0);
        assert_eq!(property("sub-border-style"), "outline-and-shadow");
        assert_eq!(property("sub-ass-override"), "scale");
        assert_eq!(property("audio-device"), "auto");
        assert!(property("af").contains("@other"));
        assert!(!property("af").contains("@lanterna-dialogue"));

        f.player.update_settings(Settings { clearer_dialogue: true, ..Settings::default() }).unwrap();
        assert!(property("af").contains("@other"));
        assert!(property("af").contains("@lanterna-dialogue"));
        f.player.shutdown();
    });
}

#[test]
fn clearer_dialogue_follows_the_audio_track_channel_count() {
    fn write_silent_wave(path: &Path, channels: u16) {
        let rate = 48_000_u32;
        let frame_bytes = channels * 2;
        let data_bytes = rate * u32::from(frame_bytes) * 5;
        let mut wave = b"RIFF".to_vec();
        wave.extend((36 + data_bytes).to_le_bytes());
        wave.extend(b"WAVEfmt ");
        wave.extend(16_u32.to_le_bytes()); // PCM format chunk size.
        wave.extend(1_u16.to_le_bytes()); // PCM format tag.
        wave.extend(channels.to_le_bytes());
        wave.extend(rate.to_le_bytes());
        wave.extend((rate * u32::from(frame_bytes)).to_le_bytes());
        wave.extend(frame_bytes.to_le_bytes());
        wave.extend(16_u16.to_le_bytes());
        wave.extend(b"data");
        wave.extend(data_bytes.to_le_bytes());
        wave.resize(44 + data_bytes as usize, 0);
        std::fs::write(path, wave).unwrap();
    }

    run(120, |dll| {
        let f = start(&dll, |c| {
            c.settings.clearer_dialogue = true;
            c.mpv_options.push(("audio-channels".into(), "stereo".into()));
            c.mpv_options.push(("ad-lavc-downmix".into(), "no".into()));
            c.mpv_options.push(("pause".into(), "yes".into()));
        });
        let surround = f.data.path().join("surround.wav");
        let stereo = f.data.path().join("stereo.wav");
        write_silent_wave(&surround, 6);
        write_silent_wave(&stereo, 2);
        f.player.open(&surround).unwrap();
        let has_downmix = || f.player.mpv_property("af").unwrap().contains("pan=stereo");
        wait_for(30, "surround audio downmix", has_downmix);
        let surround_id = f.player.state().audio_track.unwrap();
        f.player.mpv_command(&["audio-add", stereo.to_str().unwrap(), "select"]).unwrap();
        // The player is paused, so mpv only decodes (and reports the channel count of) a newly selected
        // audio track once it has been asked to seek: without the nudge the filter has nothing to
        // react to and the wait below depends on how fast mpv happens to get there.
        f.player.mpv_command(&["seek", "0", "absolute+exact"]).unwrap();
        wait_for(30, "stereo audio compressor", || {
            f.player.state().audio_track.is_some_and(|id| id != surround_id) && !has_downmix()
        });
        f.player.select_audio(surround_id).unwrap();
        f.player.mpv_command(&["seek", "0", "absolute+exact"]).unwrap();
        wait_for(30, "surround downmix restored", has_downmix);
        f.player.shutdown();
    });
}

#[test]
fn subtitle_bottom_inset_sets_and_restores_the_position() {
    run(30, |dll| {
        let f = start(&dll, |_| {});
        f.player.set_subtitle_bottom_inset(Some(150), 1080).unwrap();
        assert_eq!(f.player.mpv_property("sub-pos").unwrap().parse::<f64>().unwrap(), 89.0);
        f.player.set_subtitle_bottom_inset(None, 1080).unwrap();
        assert_eq!(f.player.mpv_property("sub-pos").unwrap().parse::<f64>().unwrap(), 100.0);
    });
}

#[test]
fn subtitle_visibility_leaves_the_track_selected_and_resets_on_load() {
    run(20, |dll| {
        let f = start(&dll, |c| c.settings.subtitle_mode = SubtitleMode::Always);
        open_and_wait(&f, "multi-audio-subs.mkv");
        let track = f.player.mpv_property("sid").unwrap();
        assert_ne!(track, "no");
        let prefs = f.player.file_preferences();
        let visibility = || f.player.mpv_property("sub-visibility").unwrap();
        f.player.set_subtitle_visibility(false).unwrap();
        assert_eq!(visibility(), "no");
        assert_eq!(f.player.mpv_property("sid").unwrap(), track);
        f.player.set_subtitle_visibility(true).unwrap();
        assert_eq!(visibility(), "yes");
        assert_eq!(f.player.file_preferences(), prefs);

        f.player.set_subtitle_visibility(false).unwrap();
        open_and_wait(&f, "h264-1080p.mp4");
        assert_eq!(visibility(), "yes");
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
fn embedded_cover_stays_unselected_during_audio_playback() {
    let name = "audio/cover-embedded.mp3";
    if !sample_or_skip(name) {
        return;
    }
    run(30, move |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, name);
        assert_eq!(info.kind, MediaKind::Audio);
        assert_eq!(info.title.as_deref(), Some("Test Tone"));
        assert_eq!(info.artist.as_deref(), Some("Lanterna"));
        assert_eq!(info.album.as_deref(), Some("Samples"));
        assert_eq!((info.video_width, info.video_height), (0, 0));
        assert!(info.tracks.iter().any(|t| t.kind == TrackKind::Video && t.albumart));
        wait_for(5, "audio playback", || f.player.state().position > 0.1);
        assert_eq!(f.player.mpv_property("vid").unwrap(), "no");
        assert!(f.player.mpv_property("current-vo").is_err());
        f.player.shutdown();
    });
}

#[test]
fn short_audio_saves_no_position_but_an_audiobook_resumes() {
    let short = "audio/no-cover.opus";
    let long = "audio/audiobook.m4b";
    if !sample_or_skip(short) || !sample_or_skip(long) {
        return;
    }
    run(60, move |dll| {
        let f = start(&dll, |cfg| {
            cfg.resume_rules.min_position = 0.5;
            cfg.resume_rules.end_margin = 0.5;
            cfg.mpv_options.push(("pause".into(), "yes".into()));
        });
        assert_eq!(open_and_wait(&f, short).kind, MediaKind::Audio);
        f.player.seek_absolute(2.0).unwrap();
        wait_for(5, "seek in short audio", || (1.5..2.5).contains(&f.player.state().position));
        assert_eq!(open_and_wait(&f, short).resume_position, None);
        assert!(ResumeStore::load(f.data.path()).is_empty());

        let info = open_and_wait(&f, long);
        assert_eq!(info.kind, MediaKind::Audio);
        assert!((1499.0..1501.0).contains(&info.duration));
        f.player.seek_absolute(600.0).unwrap();
        wait_for(10, "audiobook position saved", || {
            (599.0..601.0).contains(&f.player.state().position) && ResumeStore::load(f.data.path()).len() == 1
        });
        let info = open_and_wait(&f, long);
        assert!(info.resume_position.is_some_and(|p| (599.0..601.0).contains(&p)));
        wait_for(5, "audiobook playback starts at the saved position", || {
            f.player.mpv_property("time-pos").ok().and_then(|p| p.parse::<f64>().ok())
                .is_some_and(|p| (599.0..601.0).contains(&p))
        });
        f.player.shutdown();
        assert_eq!(ResumeStore::load(f.data.path()).len(), 1);
    });
}

#[test]
fn cover_art_prefers_embedded_then_folder_and_ignores_video() {
    let embedded = "audio/cover-embedded.mp3";
    let folder = "audio/flac-folder/track.flac";
    let no_cover = "audio/no-cover.opus";
    let video = "h264-1080p.mp4";
    if ![embedded, folder, no_cover, video].into_iter().all(sample_or_skip) {
        return;
    }
    run(60, move |dll| {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let generator = ThumbnailGenerator::new(MpvLib::load(&dll).unwrap(), &cache).unwrap();
        let mp3 = dir.path().join("track.mp3");
        let flac = dir.path().join("track.flac");
        let video_copy = dir.path().join("video.mka");
        let cover = dir.path().join("FrOnT.JpEg");
        std::fs::copy(sample(embedded), &mp3).unwrap();
        std::fs::copy(sample(folder), &flac).unwrap();
        std::fs::copy(sample(video), &video_copy).unwrap();
        std::fs::copy(sample("audio/flac-folder/cover.jpg"), &cover).unwrap();

        let art = generator.cover_art(&mp3).unwrap().unwrap();
        assert!(art.starts_with(&cache));
        assert!(std::fs::read(&art).unwrap().starts_with(&[0xff, 0xd8]));
        assert_eq!(generator.cover_art(&mp3).unwrap(), Some(art));
        assert_eq!(generator.cover_art(&sample(folder)).unwrap(), Some(sample("audio/flac-folder/cover.jpg")));
        assert_eq!(generator.cover_art(&flac).unwrap(), Some(cover));
        assert_eq!(generator.cover_art(&sample(no_cover)).unwrap(), None);
        assert_eq!(generator.cover_art(&video_copy).unwrap(), None);
        assert!(generator.thumbnail_at(&video_copy, 0.0).unwrap().is_file());
    });
}

#[test]
fn resume_is_written_and_applied_on_reopen() {
    run(120, |dll| {
        let data = tempfile::tempdir().unwrap();
        let rules = ResumeRules { min_duration: 0.0, min_position: 5.0, end_margin: 3.0, max_fraction: 0.95 };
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
fn save_resume_now_writes_the_current_position_and_keeps_playing() {
    run(120, |dll| {
        let data = tempfile::tempdir().unwrap();
        let mut cfg = PlayerConfig::new(dll.to_path_buf(), data.path().to_path_buf());
        cfg.resume_rules = ResumeRules { min_duration: 0.0, min_position: 5.0, end_margin: 3.0, max_fraction: 0.95 };
        let rec = Arc::new(Recorder::default());
        let p = Player::new(cfg, rec.clone()).unwrap();
        p.open(&sample("h264-1080p.mp4")).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        p.seek_absolute(12.0).unwrap();
        wait_for(10, "seek", || (p.state().position - 12.0).abs() < 1.5);
        p.set_paused(true).unwrap();
        p.save_resume_now();
        let saved = ResumeStore::load(data.path());
        assert_eq!(saved.len(), 1);
        let text = std::fs::read_to_string(data.path().join("resume.json")).unwrap();
        let position: f64 = text.split("\"position\":").nth(1).unwrap().split([',', '}']).next().unwrap().parse().unwrap();
        assert!((10.0..14.0).contains(&position), "saved {position}");
        // Not stopped: the player still answers.
        p.set_paused(false).unwrap();
        wait_for(10, "playing again", || !p.state().paused);
        p.shutdown();
    });
}

#[test]
fn reaching_the_end_clears_the_resume_entry() {
    run(120, |dll| {
        let data = tempfile::tempdir().unwrap();
        let mut cfg = PlayerConfig::new(dll.clone(), data.path().to_path_buf());
        cfg.resume_rules = ResumeRules { min_duration: 0.0, min_position: 2.0, end_margin: 1.0, max_fraction: 0.95 };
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

/// Pressing play on the last frame of a finished file starts it again from the beginning.
#[test]
fn resuming_at_the_end_plays_again_from_the_start() {
    run(120, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "multi-audio-subs.mkv");
        f.player.set_speed(4.0).unwrap();
        f.player.seek_absolute(18.0).unwrap();
        wait_for(30, "end of file", || f.rec.eof.lock().unwrap().contains(&EndReason::Eof));
        wait_for(10, "paused at the end", || {
            let st = f.player.state();
            st.eof_reached && st.paused
        });
        f.player.set_speed(1.0).unwrap();
        f.player.toggle_pause().unwrap();
        wait_for(10, "playing from the start", || {
            let st = f.player.state();
            !st.paused && !st.eof_reached && st.position < 5.0
        });
        // The same through `set_paused(false)`, which media keys use.
        f.player.seek_absolute(19.5).unwrap();
        wait_for(30, "end of file again", || f.player.state().eof_reached);
        f.player.set_paused(false).unwrap();
        wait_for(10, "playing from the start again", || {
            let st = f.player.state();
            !st.paused && !st.eof_reached && st.position < 5.0
        });
        f.player.shutdown();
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
fn explicit_playlist_replaces_folder_order_and_can_repeat() {
    run(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let paths = ["ep1.mkv", "ep2.mkv", "ep10.mkv"].map(|name| dir.path().join(name));
        for path in &paths {
            std::fs::copy(sample("multi-audio-subs.mkv"), path).unwrap();
        }
        let f = start(&dll, |_| {});
        f.player.set_repeat(lanterna_core::Repeat::Folder).unwrap();
        f.player.open_files([&paths[2], &paths[0]]).unwrap();
        wait_for(20, "ep10 loaded", || f.rec.loaded.lock().unwrap().len() == 1);
        assert!(f.rec.loaded.lock().unwrap()[0].path.ends_with("ep10.mkv"));
        assert_eq!(f.player.folder_position(), Some((0, 2)));
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "ep1 loaded", || f.rec.loaded.lock().unwrap().len() == 2);
        assert!(f.rec.loaded.lock().unwrap()[1].path.ends_with("ep1.mkv"));
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "ep10 loaded again", || f.rec.loaded.lock().unwrap().len() == 3);
        assert!(f.rec.loaded.lock().unwrap()[2].path.ends_with("ep10.mkv"));
        f.player.shutdown();
    });
}

#[test]
fn playlist_jump_keeps_playback_order_and_ignores_a_stale_row() {
    run(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let paths = ["ep1.mkv", "ep2.mkv", "ep10.mkv"].map(|name| dir.path().join(name));
        for path in &paths {
            std::fs::copy(sample("multi-audio-subs.mkv"), path).unwrap();
        }
        let f = start(&dll, |_| {});
        f.player.open_files([&paths[2], &paths[0], &paths[1]]).unwrap();
        wait_for(20, "first playlist file loaded", || f.rec.loaded.lock().unwrap().len() == 1);
        assert!(!f.player.play_playlist_item(2, &paths[0]).unwrap());
        assert!(f.player.play_playlist_item(2, &paths[1]).unwrap());
        wait_for(20, "selected playlist file loaded", || f.rec.loaded.lock().unwrap().len() == 2);
        assert!(f.rec.loaded.lock().unwrap()[1].path.ends_with("ep2.mkv"));
        let list = f.player.playlist().unwrap();
        assert_eq!(list.index(), 2);
        assert_eq!(list.items(), [paths[2].clone(), paths[0].clone(), paths[1].clone()]);
        f.player.set_shuffle(true).unwrap();
        let shuffled = f.player.playlist().unwrap();
        assert_eq!(shuffled.index(), 0);
        assert_eq!(shuffled.current(), Some(paths[1].as_path()));
    });
}

#[test]
fn ab_loop_is_active_only_for_its_file() {
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "h264-1080p.mp4");
        wait_for(10, "first frame", || f.rec.restarts.load(Ordering::SeqCst) != 0);
        let prop = |name| f.player.mpv_property(name).unwrap();
        f.player.set_ab_loop(&info.path, Some((1.0, 2.0))).unwrap();
        assert_eq!(prop("ab-loop-a").parse::<f64>().unwrap(), 1.0);
        assert_eq!(prop("ab-loop-b").parse::<f64>().unwrap(), 2.0);
        f.player.set_ab_loop("stale path", None).unwrap();
        assert_eq!(prop("ab-loop-a").parse::<f64>().unwrap(), 1.0);
        f.player.set_ab_loop(&info.path, None).unwrap();
        assert_eq!((prop("ab-loop-a"), prop("ab-loop-b")), ("no".into(), "no".into()));
        f.player.set_ab_loop(&info.path, Some((1.0, 2.0))).unwrap();
        open_and_wait(&f, "multi-audio-subs.mkv");
        assert_eq!((prop("ab-loop-a"), prop("ab-loop-b")), ("no".into(), "no".into()));
    });
}

#[test]
fn automatic_deinterlacing_only_activates_for_interlaced_video() {
    let interlaced = "mpeg2-interlaced.ts";
    let progressive = "h264-1080p.mp4";
    if ![interlaced, progressive].into_iter().all(sample_or_skip) {
        return;
    }
    run(60, move |dll| {
        let f = start(&dll, |_| {});
        assert_eq!(f.player.mpv_property("deinterlace").unwrap(), "auto");
        for (sample, expected) in [(progressive, "no"), (interlaced, "yes"), (progressive, "no")] {
            let restarts = f.rec.restarts.load(Ordering::SeqCst);
            open_and_wait(&f, sample);
            wait_for(10, "automatic deinterlacing", || {
                f.rec.restarts.load(Ordering::SeqCst) > restarts
                    && f.player.mpv_property("deinterlace-active").is_ok_and(|value| value == expected)
            });
            eprintln!("{sample}: deinterlace-active={expected}");
        }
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
        // The back step can unpause for a moment while mpv seeks, so wait for the paused state to settle.
        wait_for(5, "paused after the frame steps", || p.state().paused);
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
            cfg.resume_rules = ResumeRules { min_duration: 0.0, min_position: 5.0, end_margin: 3.0, max_fraction: 0.95 };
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
            cfg.resume_rules = ResumeRules { min_duration: 0.0, min_position: 5.0, end_margin: 3.0, max_fraction: 0.95 };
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
        cfg.resume_rules = ResumeRules { min_duration: 0.0, min_position: 5.0, end_margin: 3.0, max_fraction: 0.95 };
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

// --- 360 degree video ---------------------------------------------------------------------------

fn sample_or_skip(name: &str) -> bool {
    let ok = sample(name).is_file();
    if !ok {
        eprintln!("SKIPPED: sample {name} missing (run tools/make-samples.sh)");
    }
    ok
}

#[test]
fn detection_reads_every_sample_flavour() {
    if !sample_or_skip("360-equirect-mono.mp4") {
        return;
    }
    let d = |n: &str| lanterna_core::projection::detect(&sample(n));
    let mono = d("360-equirect-mono.mp4").expect("V2 mono");
    assert_eq!((mono.kind, mono.stereo), (ProjectionKind::Equirectangular, StereoLayout::Mono));
    assert_eq!((mono.yaw, mono.pitch, mono.roll, mono.coverage_h, mono.coverage_v), (0.0, 0.0, 0.0, 360.0, 180.0));
    assert_eq!(mono.source, ProjectionSource::Metadata);
    let mkv = d("360-equirect-mono.mkv").expect("MKV");
    assert_eq!((mkv.kind, mkv.stereo), (ProjectionKind::Equirectangular, StereoLayout::Mono));
    let v1 = d("360-equirect-v1.mp4").expect("Google V1");
    assert_eq!((v1.kind, v1.yaw), (ProjectionKind::Equirectangular, 90.0));
    let tb = d("360-equirect-stereo-tb.mp4").expect("top-bottom");
    assert_eq!(tb.stereo, StereoLayout::TopBottom);
    for flat in ["360-equirect-nometa.mp4", "h264-1080p.mp4", "hevc10-hdr10-2160p.mp4", "multi-audio-subs.mkv", "truncated.mp4", "subs.ass"] {
        assert_eq!(d(flat), None, "{flat}");
    }
}

#[test]
fn media_info_and_state_report_the_projection() {
    if !sample_or_skip("360-equirect-mono.mp4") {
        return;
    }
    run(90, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "h264-1080p.mp4");
        assert_eq!(info.projection, Projection::flat());
        assert_eq!(f.player.projection(), Projection::flat());
        assert_eq!(f.player.view(), ViewState::default());
        assert_eq!(f.player.mpv_property("glsl-shaders").unwrap(), "");
        f.player.set_aspect_override(Some(4.0 / 3.0)).unwrap();
        f.player.set_fill_screen(true).unwrap();
        assert_eq!(f.player.mpv_property("panscan").unwrap().parse::<f64>().unwrap(), 1.0);
        assert!(f.player.mpv_property("video-aspect-override").unwrap().parse::<f64>().unwrap() > 1.3);

        let info = open_and_wait(&f, "360-equirect-mono.mp4");
        assert_eq!(info.projection.kind, ProjectionKind::Equirectangular);
        assert!(info.projection.is_360());
        assert_eq!(f.player.projection(), info.projection);
        // Shader on, output stretched to the window for the shader.
        assert!(f.player.mpv_property("glsl-shaders").unwrap().contains("equirect.glsl"));
        assert_eq!(f.player.mpv_property("keepaspect").unwrap(), "no");
        f.player.set_fill_screen(true).unwrap();
        assert_eq!(f.player.mpv_property("panscan").unwrap().parse::<f64>().unwrap(), 0.0);

        // Back to a flat file: everything restored.
        let info = open_and_wait(&f, "h264-1080p.mp4");
        assert_eq!(info.projection, Projection::flat());
        assert_eq!(f.player.mpv_property("glsl-shaders").unwrap(), "");
        assert_eq!(f.player.mpv_property("keepaspect").unwrap(), "yes");
        assert_eq!(f.player.mpv_property("panscan").unwrap().parse::<f64>().unwrap(), 0.0);

        // MKV, V1 (initial heading 90) and top-bottom stereo.
        assert_eq!(open_and_wait(&f, "360-equirect-mono.mkv").projection.kind, ProjectionKind::Equirectangular);
        let v1 = open_and_wait(&f, "360-equirect-v1.mp4");
        assert_eq!(v1.projection.yaw, 90.0);
        assert_eq!(f.player.view().yaw, 90.0, "the view starts at the metadata direction");
        let tb = open_and_wait(&f, "360-equirect-stereo-tb.mp4");
        assert_eq!(tb.projection.stereo, StereoLayout::TopBottom);
        assert!(f.player.mpv_property("glsl-shader-opts").unwrap().contains("eq_stereo=1"));
        // A file without metadata stays flat.
        assert_eq!(open_and_wait(&f, "360-equirect-nometa.mp4").projection, Projection::flat());
        f.player.shutdown();
    });
}

#[test]
fn view_setters_clamp_wrap_and_reach_mpv() {
    if !sample_or_skip("360-equirect-mono.mp4") {
        return;
    }
    run(90, |dll| {
        let f = start(&dll, |_| {});
        // Not a 360 video: calls are accepted and change nothing.
        open_and_wait(&f, "h264-1080p.mp4");
        f.player.set_view(10.0, 10.0, 60.0).unwrap();
        assert_eq!(f.player.view(), ViewState::default());

        open_and_wait(&f, "360-equirect-mono.mp4");
        assert_eq!(f.player.view(), ViewState::default());
        f.player.set_view(190.0, 120.0, 10.0).unwrap();
        let v = f.player.view();
        assert_eq!((v.yaw, v.pitch, v.fov), (-170.0, 90.0, 30.0));
        f.player.set_view(10.0, -20.0, 200.0).unwrap();
        assert_eq!((f.player.view().yaw, f.player.view().pitch, f.player.view().fov), (10.0, -20.0, 120.0));
        f.player.set_view(0.0, 0.0, 90.0).unwrap();
        f.player.rotate_view(175.0, 100.0).unwrap();
        f.player.rotate_view(10.0, 0.0).unwrap();
        let v = f.player.view();
        assert_eq!((v.yaw, v.pitch), (-175.0, 90.0));
        f.player.zoom_view(2.0).unwrap();
        assert_eq!(f.player.view().fov, 45.0);
        f.player.zoom_view(100.0).unwrap();
        assert_eq!(f.player.view().fov, 30.0);
        f.player.zoom_view(0.01).unwrap();
        assert_eq!(f.player.view().fov, 120.0);
        assert!(matches!(f.player.zoom_view(0.0), Err(CoreError::InvalidArgument(_))));
        assert!(f.player.set_view(f64::NAN, 0.0, 90.0).is_err());
        // The latest value reaches mpv through the view thread.
        f.player.set_view(33.0, 22.0, 70.0).unwrap();
        wait_for(5, "view pushed to mpv", || {
            let o = f.player.mpv_property("glsl-shader-opts").unwrap_or_default();
            o.contains("eq_yaw=33.0000") && o.contains("eq_pitch=22.0000") && o.contains("eq_fov=70.0000")
        });
        f.player.reset_view().unwrap();
        assert_eq!(f.player.view(), ViewState::default());
        wait_for(5, "reset pushed", || f.player.mpv_property("glsl-shader-opts").unwrap_or_default().contains("eq_yaw=0.0000"));

        // A burst of updates (a fast drag) returns at once and the last one wins.
        let t = Instant::now();
        for i in 0..2000 {
            f.player.rotate_view(0.05, 0.0).unwrap();
            let _ = i;
        }
        assert!(t.elapsed() < Duration::from_millis(100), "2000 view updates took {:?}", t.elapsed());
        let want = f.player.view();
        wait_for(5, "last value pushed", || {
            f.player.mpv_property("glsl-shader-opts").unwrap_or_default().contains(&format!("eq_yaw={:.4}", want.yaw))
        });
        f.player.shutdown();
    });
}

#[test]
fn projection_override_on_a_flat_file_and_back() {
    if !sample_or_skip("360-equirect-nometa.mp4") {
        return;
    }
    run(90, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "360-equirect-nometa.mp4");
        assert_eq!(info.projection, Projection::flat());
        assert_eq!(f.player.mpv_property("glsl-shaders").unwrap(), "");

        f.player.set_projection(Some(ProjectionOverride::Equirectangular { stereo: StereoLayout::Mono })).unwrap();
        let p = f.player.projection();
        assert!(p.is_360() && p.source == ProjectionSource::Override);
        // The player keeps one pending notice and the event thread delivers the latest, so each
        // change has to be heard before the next one or two of them merge into one call.
        wait_for(5, "first projection heard", || !f.rec.projections.lock().unwrap().is_empty());
        assert!(f.player.mpv_property("glsl-shaders").unwrap().contains("equirect.glsl"));
        assert_eq!(f.player.mpv_property("keepaspect").unwrap(), "no");
        f.player.set_view(40.0, 0.0, 60.0).unwrap();
        assert_eq!(f.player.view().yaw, 40.0);

        // Switching between overrides keeps the shader, restarts the view and tells the listener.
        f.player.set_projection(Some(ProjectionOverride::Equirectangular180 { stereo: StereoLayout::TopBottom })).unwrap();
        assert_eq!(f.player.view(), ViewState::default());
        wait_for(5, "second projection heard", || f.rec.projections.lock().unwrap().len() >= 2);
        let o = f.player.mpv_property("glsl-shader-opts").unwrap();
        assert!(o.contains("eq_cov_h=180.0000") && o.contains("eq_stereo=1"), "{o}");

        f.player.set_projection(None).unwrap();
        assert_eq!(f.player.projection(), Projection::flat());
        assert_eq!(f.player.mpv_property("glsl-shaders").unwrap(), "");
        assert_eq!(f.player.mpv_property("keepaspect").unwrap(), "yes");
        wait_for(5, "listener told", || f.rec.projections.lock().unwrap().len() >= 3);
        let seen = f.rec.projections.lock().unwrap().clone();
        assert!(seen[0].is_360() && seen[1].coverage_h == 180.0 && seen[2] == Projection::flat(), "{seen:?}");

        // Forcing flat on a real 360 file, then automatic again; an override does not survive another file.
        open_and_wait(&f, "360-equirect-mono.mp4");
        assert!(f.player.projection().is_360());
        f.player.set_projection(Some(ProjectionOverride::Flat)).unwrap();
        assert!(!f.player.projection().is_360());
        assert_eq!(f.player.mpv_property("glsl-shaders").unwrap(), "");
        f.player.set_projection(None).unwrap();
        assert!(f.player.projection().is_360());
        f.player.set_projection(Some(ProjectionOverride::Flat)).unwrap();
        let info = open_and_wait(&f, "360-equirect-mono.mkv");
        assert!(info.projection.is_360(), "the override was for the previous file");
        f.player.shutdown();
    });
}

#[test]
fn screenshot_of_a_360_video_does_not_break_headless() {
    if !sample_or_skip("360-equirect-mono.mp4") {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "360-equirect-mono.mp4");
        // Headless (vo=null): must be an error or a file, never a hang or panic.
        let out = f.data.path().join("shot.png");
        let _ = f.player.screenshot(&out);
        f.player.shutdown();
    });
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

#[test]
fn normal_files_pay_nothing_for_360_detection() {
    run(120, |dll| {
        // The detector alone: a few small reads on every normal file, nothing for other extensions.
        for name in ["h264-1080p.mp4", "hevc10-hdr10-2160p.mp4", "multi-audio-subs.mkv"] {
            let path = sample(name);
            if !path.is_file() {
                continue;
            }
            let runs: Vec<Duration> = (0..30)
                .map(|_| {
                    let t = Instant::now();
                    assert_eq!(lanterna_core::projection::detect(&path), None);
                    t.elapsed()
                })
                .collect();
            let m = median(runs);
            eprintln!("detect({name}) median {m:?}");
            assert!(m < Duration::from_millis(5), "detection of {name} took {m:?}");
        }
        // Whole load: the same file with and without an extension the detector looks at.
        let src = sample("h264-1080p.mp4");
        if !src.is_file() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let with = dir.path().join("a.mp4");
        let without = dir.path().join("a.mpeg4");
        std::fs::copy(&src, &with).unwrap();
        std::fs::copy(&src, &without).unwrap();
        let f = start(&dll, |_| {});
        let load_time = |p: &Path| {
            let before = f.rec.loaded.lock().unwrap().len();
            let t = Instant::now();
            f.player.open(p).unwrap();
            wait_for(20, "loaded", || f.rec.loaded.lock().unwrap().len() > before);
            t.elapsed()
        };
        let _ = load_time(&with); // warm the shader cache and the file cache
        let (mut a, mut b) = (Vec::new(), Vec::new());
        for _ in 0..7 {
            a.push(load_time(&with));
            b.push(load_time(&without));
        }
        // The fastest load of each is compared, with room for a slow virtual machine: the detection itself takes microseconds (see above).
        let (ma, mb) = (a.iter().min().copied().unwrap(), b.iter().min().copied().unwrap());
        eprintln!("load: with detection {ma:?}, without {mb:?}");
        assert!(ma < mb + Duration::from_millis(100), "detection added {:?}", ma.saturating_sub(mb));
        f.player.shutdown();
    });
}

/// Renders the 360 view to images in `core/target-360-check/` through a real (minimised) mpv window.
/// Run by hand: `cargo test -p lanterna-core --test integration -- --ignored --test-threads=1 render_360`.
#[test]
#[ignore = "opens an mpv window and writes images; run by hand"]
fn render_360_check_images() {
    if !sample_or_skip("360-equirect-mono.mp4") {
        return;
    }
    run(180, |dll| {
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target-360-check");
        std::fs::create_dir_all(&out).unwrap();
        let f = start(&dll, |c| {
            for (k, v) in [("vo", "gpu-next"), ("force-window", "yes"), ("geometry", "1280x720"), ("window-minimized", "yes"), ("hwdec", "auto-safe")] {
                c.mpv_options.push((k.into(), v.into()));
            }
        });
        let shot = |f: &Fixture, name: &str, yaw: f64, pitch: f64, fov: f64| {
            f.player.set_view(yaw, pitch, fov).unwrap();
            let want = format!("eq_fov={:.4}", f.player.view().fov);
            wait_for(5, "view pushed", || f.player.mpv_property("glsl-shader-opts").unwrap_or_default().contains(&want));
            std::thread::sleep(Duration::from_millis(400));
            f.player.screenshot(&out.join(name)).unwrap();
        };
        open_and_wait(&f, "360-equirect-mono.mp4");
        f.player.set_paused(true).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        for (name, yaw, pitch, fov) in [
            ("mono-yaw000-pitch00-fov90.png", 0.0, 0.0, 90.0),
            ("mono-yaw090-pitch00-fov90.png", 90.0, 0.0, 90.0),
            ("mono-yaw180-pitch00-fov90.png", 180.0, 0.0, 90.0),
            ("mono-yaw-090-pitch00-fov90.png", -90.0, 0.0, 90.0),
            ("mono-yaw000-pitch45-fov60.png", 0.0, 45.0, 60.0),
            ("mono-yaw000-pitch-45-fov100.png", 0.0, -45.0, 100.0),
            ("mono-yaw000-pitch90-fov100.png", 0.0, 90.0, 100.0),
            ("mono-yaw000-pitch-90-fov100.png", 0.0, -90.0, 100.0),
            ("mono-yaw180-pitch00-fov120-seam.png", 180.0, 0.0, 120.0),
            ("mono-yaw045-pitch20-fov30-zoomed.png", 45.0, 20.0, 30.0),
            ("mono-yaw000-pitch00-fov120-wide.png", 0.0, 0.0, 120.0),
        ] {
            shot(&f, name, yaw, pitch, fov);
        }
        // Roll from a forced override is not exposed by the setters; stereo and the MKV/V1 files:
        open_and_wait(&f, "360-equirect-stereo-tb.mp4");
        f.player.set_paused(true).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        shot(&f, "stereo-tb-yaw000-pitch00-fov90.png", 0.0, 0.0, 90.0);
        open_and_wait(&f, "360-equirect-v1.mp4");
        f.player.set_paused(true).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        f.player.reset_view().unwrap();
        shot(&f, "v1-initial-heading90.png", f.player.view().yaw, 0.0, 90.0);
        // A flat file with metadata missing, forced to 360 and back.
        open_and_wait(&f, "360-equirect-nometa.mp4");
        f.player.set_paused(true).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        f.player.screenshot(&out.join("nometa-flat-before-override.png")).unwrap();
        f.player.set_projection(Some(ProjectionOverride::Equirectangular { stereo: StereoLayout::Mono })).unwrap();
        shot(&f, "nometa-forced-360-yaw000.png", 0.0, 0.0, 90.0);
        f.player.set_projection(None).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        f.player.screenshot(&out.join("nometa-flat-after-override.png")).unwrap();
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

/// The shell can switch output options at runtime (the macOS EDR path sets mpv's target colour space) and
/// read them back; a bad value is an error, not a panic.
#[test]
fn mpv_property_can_be_set_at_runtime() {
    run(30, |dll| {
        let f = start(&dll, |c| c.render_api = true);
        f.player.set_mpv_property("target-trc", "pq").unwrap();
        f.player.set_mpv_property("target-peak", "1600").unwrap();
        assert_eq!(f.player.mpv_property("target-trc").unwrap(), "pq");
        assert_eq!(f.player.mpv_property("target-peak").unwrap(), "1600");
        f.player.set_mpv_property("target-trc", "auto").unwrap();
        assert_eq!(f.player.mpv_property("target-trc").unwrap(), "auto");
        assert!(f.player.set_mpv_property("target-trc", "not-a-curve").is_err());
        f.player.shutdown();
        assert!(f.player.set_mpv_property("target-trc", "pq").is_err());
    });
}

/// In render API mode the host projects 360 video: the core detects and reports the projection and keeps
/// the view, but sets no shader and no output option in mpv. The sample has a (silent) audio track because
/// without a renderer mpv only gets as far as loading when there is audio to play.
#[test]
fn render_mode_reports_projection_without_shader() {
    if !sample_or_skip("360-equirect-mono-audio.mp4") {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |c| c.render_api = true);
        let info = open_and_wait(&f, "360-equirect-mono-audio.mp4");
        assert!(info.projection.is_360());
        assert_eq!(f.player.projection(), info.projection);
        assert_eq!(f.player.mpv_property("glsl-shaders").unwrap(), "");
        // No shader, but the sphere still needs mpv's own aspect, zoom and pan out of the way.
        assert_eq!(f.player.mpv_property("keepaspect").unwrap(), "no");
        f.player.set_view(40.0, 10.0, 60.0).unwrap();
        assert_eq!(f.player.view(), ViewState { yaw: 40.0, pitch: 10.0, roll: 0.0, fov: 60.0 });
        f.player.rotate_view(10.0, 0.0).unwrap();
        assert_eq!(f.player.view().yaw, 50.0);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(f.player.mpv_property("glsl-shaders").unwrap(), "");
        f.player.set_projection(Some(ProjectionOverride::Flat)).unwrap();
        wait_for(10, "projection notice", || !f.rec.projections.lock().unwrap().is_empty());
        assert!(!f.player.projection().is_360());
        assert_eq!(f.player.mpv_property("keepaspect").unwrap(), "yes");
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

#[test]
fn cast_media_describes_the_loaded_file() {
    use lanterna_core::cast::{AudioCodec, Container, Hdr, SubCodec, VideoCodec};
    if !sample_or_skip("multi-audio-subs.mkv") || !sample_or_skip("hevc10-hdr10-2160p.mp4") {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "multi-audio-subs.mkv");
        let m = f.player.cast_media().unwrap();
        assert_eq!(m.container, Container::Matroska);
        assert!(m.duration.is_some_and(|d| d > 0.0));
        let v = m.video.as_ref().expect("video");
        assert_eq!(v.codec, VideoCodec::H264);
        assert_eq!(v.bit_depth, 8);
        assert_eq!(v.hdr, Hdr::Sdr);
        let audio_tracks = info.tracks.iter().filter(|t| t.kind == TrackKind::Audio).count();
        let sub_tracks = info.tracks.iter().filter(|t| t.kind == TrackKind::Subtitle).count();
        assert_eq!((m.audio.len(), m.subtitles.len()), (audio_tracks, sub_tracks));
        assert!(m.audio.len() >= 2 && m.audio.iter().all(|a| a.channels >= 1));
        assert!(m.audio.iter().any(|a| matches!(a.codec, AudioCodec::Aac | AudioCodec::Ac3 | AudioCodec::Mp3 | AudioCodec::Opus)));
        assert!(m.subtitles.iter().any(|s| s.is_text()));
        eprintln!("multi-audio-subs.mkv: {m:?}");

        open_and_wait(&f, "hevc10-hdr10-2160p.mp4");
        // The decoder reports the pixel format and the transfer function a little after the file is loaded.
        wait_for(10, "10-bit HDR10 video parameters", || {
            f.player.cast_media().ok().and_then(|m| m.video).is_some_and(|v| v.bit_depth == 10 && v.hdr == Hdr::Hdr10)
        });
        let m = f.player.cast_media().unwrap();
        eprintln!("hevc10-hdr10-2160p.mp4: {m:?}");
        assert_eq!(m.container, Container::Mp4);
        let v = m.video.as_ref().expect("video");
        assert_eq!((v.codec.clone(), v.width, v.height, v.bit_depth, v.hdr), (VideoCodec::Hevc, 3840, 2160, 10, Hdr::Hdr10));
        let _ = SubCodec::Srt;
        f.player.shutdown();
    });
}

#[test]
fn cast_media_container_of_audio_samples() {
    use lanterna_core::cast::{AudioCodec, Container};
    let names = ["audio/cover-embedded.mp3", "audio/flac-folder/track.flac", "audio/audiobook.m4b", "audio/no-cover.opus"];
    if !names.iter().all(|n| sample_or_skip(n)) {
        return;
    }
    run(90, move |dll| {
        let f = start(&dll, |_| {});
        let mut got = Vec::new();
        for n in names {
            open_and_wait(&f, n);
            let format = f.player.mpv_property("file-format").unwrap();
            let m = f.player.cast_media().unwrap();
            eprintln!("{n}: file-format={format:?} -> {:?} audio={:?} video={:?}", m.container, m.audio.iter().map(|a| a.codec.clone()).collect::<Vec<_>>(), m.video.is_some());
            assert!(m.video.is_none(), "cover art is not video: {n}");
            got.push((m.container, m.audio[0].codec.clone()));
        }
        assert_eq!(got[0], (Container::Mp3, AudioCodec::Mp3));
        assert_eq!(got[1], (Container::Flac, AudioCodec::Flac));
        assert_eq!(got[2], (Container::Mp4, AudioCodec::Aac));
        assert_eq!(got[3], (Container::Ogg, AudioCodec::Opus));
        f.player.shutdown();
    });
}

#[test]
fn synthetic_insta360_samples_are_recognised_with_their_calibration() {
    use lanterna_core::insta360::{self, Layout};
    let names = [
        "insta360/VID_20990101_000000_00_001.insv",
        "insta360/VID_20990101_000000_10_001.insv",
        "insta360/VID_20990101_000001_00_002.insv",
        "insta360/LRV_20990101_000000_11_001.insv",
        "insta360/VID_20990101_000002_00_003.insv",
    ];
    if !names.iter().all(|n| sample_or_skip(n)) {
        return;
    }
    let info = |i: usize| insta360::inspect(&sample(names[i])).unwrap_or_else(|| panic!("{} not recognised", names[i]));

    for i in [0, 1] {
        let a = info(i);
        assert_eq!(a.layout, Layout::PairOfFiles { primary: sample(names[0]), twin: Some(sample(names[1])) }, "{}", names[i]);
        assert_eq!(a.video_tracks.len(), 1);
        let t = a.trailer.as_ref().expect("the pair shares the trailer of the _00_ file");
        assert_eq!(t.model.as_deref(), Some("Insta360 Synthetic"));
        assert_eq!(t.version, 3);
        let c = t.calibration.as_ref().expect("calibration");
        assert_eq!((c.eq_width, c.eq_height), (1920, 960));
        let (l0, l1) = (c.scaled(0, 960), c.scaled(1, 960));
        for l in [l0, l1] {
            assert_eq!((l.cx, l.cy, l.radius, l.angles), (480.0, 480.0, 456.0, [0.0, 0.0, 90.0]));
        }
    }
    assert!(info(0).has_audio);

    let two = info(2);
    assert_eq!(two.layout, Layout::TwoTracks);
    assert_eq!(two.video_tracks.len(), 2);
    assert!(two.trailer.as_ref().and_then(|t| t.calibration.as_ref()).is_some());

    let lrv = info(3);
    assert_eq!(lrv.layout, Layout::SideBySide);
    assert_eq!((lrv.video_tracks[0].width, lrv.video_tracks[0].height), (1920, 960));
    assert_eq!(lrv.trailer.as_ref().and_then(|t| t.model.as_deref()), Some("Insta360 Synthetic"));

    let lonely = info(4);
    assert_eq!(lonely.layout, Layout::PairOfFiles { primary: sample(names[4]), twin: None });
    assert!(lonely.trailer.is_some());
}

#[test]
fn a_dji_osv_sample_is_detected_as_dual_fisheye_with_nominal_lenses_and_no_level() {
    if !sample_or_skip(OSV_SAMPLE) {
        return;
    }
    let p = lanterna_core::projection::detect(&sample(OSV_SAMPLE)).expect("osv detected");
    assert_eq!((p.kind, p.source), (ProjectionKind::DualFisheye, ProjectionSource::Metadata));
    assert!(p.is_360());
    let d = p.lenses.expect("lens geometry");
    assert_eq!(d.level, None);
    assert_eq!(d, lanterna_core::projection::DualFisheye::nominal(200.0));
}

#[test]
fn synthetic_insta360_samples_are_detected_as_dual_fisheye_with_their_lens_geometry() {
    let names = [
        "insta360/VID_20990101_000000_00_001.insv",
        "insta360/VID_20990101_000000_10_001.insv",
        "insta360/VID_20990101_000001_00_002.insv",
        "insta360/LRV_20990101_000000_11_001.insv",
        "insta360/VID_20990101_000002_00_003.insv",
    ];
    if !names.iter().all(|n| sample_or_skip(n)) {
        return;
    }
    for n in names {
        let p = lanterna_core::projection::detect(&sample(n)).unwrap_or_else(|| panic!("{n} not detected"));
        assert_eq!((p.kind, p.source, p.yaw, p.pitch, p.roll), (ProjectionKind::DualFisheye, ProjectionSource::Metadata, 0.0, 0.0, 0.0), "{n}");
        assert!(p.is_360(), "{n}");
        let l = p.lenses.expect("lens geometry").lenses;
        // The calibration of the samples: circles centred in their halves, radius 456/960 at 95 degrees.
        for (i, lens) in l.iter().enumerate() {
            assert!((lens.u - [0.25, 0.75][i]).abs() < 1e-9 && (lens.v - 0.5).abs() < 1e-9, "{n} lens {i}: {lens:?}");
            assert!((lens.radius - 0.475).abs() < 1e-9 && lens.half_fov == 95.0, "{n} lens {i}: {lens:?}");
            assert_eq!((lens.yaw, lens.pitch, lens.roll), ([0.0, 180.0][i], 0.0, 0.0), "{n} lens {i}");
        }
    }
}

// --- Insta360 files: both lenses merged ------------------------------------------------------------

const INSTA_PAIR: &str = "insta360/VID_20990101_000000_00_001.insv";
const INSTA_PAIR_SECOND: &str = "insta360/VID_20990101_000000_10_001.insv";
const INSTA_TWO_TRACKS: &str = "insta360/VID_20990101_000001_00_002.insv";
const INSTA_LRV: &str = "insta360/LRV_20990101_000000_11_001.insv";
const INSTA_LONE: &str = "insta360/VID_20990101_000002_00_003.insv";
/// A DJI Osmo 360 style file: two video tracks, no Insta360 trailer.
const OSV_SAMPLE: &str = "insta360/CAM_20990101000000_0001_D.OSV";

fn insta_samples_present() -> bool {
    [INSTA_PAIR, INSTA_PAIR_SECOND, INSTA_TWO_TRACKS, INSTA_LRV, INSTA_LONE].iter().all(|n| sample_or_skip(n))
}

/// Waits for the first frame and returns the size mpv really plays.
fn played_size(f: &Fixture) -> (i64, i64) {
    wait_for(20, "first frame", || f.player.mpv_property("video-params/w").is_ok());
    let n = |k: &str| f.player.mpv_property(k).unwrap().parse::<i64>().unwrap();
    (n("video-params/w"), n("video-params/h"))
}

fn assert_merged_and_playing(f: &Fixture, info: &MediaInfo) {
    assert_eq!(played_size(f), (1920, 960));
    assert_eq!((info.video_width, info.video_height), (1920, 960));
    assert_eq!(info.projection.kind, ProjectionKind::DualFisheye);
    assert!(!info.insta360_missing_twin);
    wait_for(10, "playback advances", || f.player.state().position > 0.3);
    f.player.seek_absolute(1.0).unwrap();
    wait_for(10, "seek lands", || (f.player.state().position - 1.0).abs() < 0.5 && f.rec.restarts.load(Ordering::SeqCst) > 1);
    wait_for(10, "playback goes on after the seek", || f.player.state().position > 1.3);
    assert!(f.rec.errors.lock().unwrap().is_empty(), "{:?}", f.rec.errors.lock().unwrap());
}

#[test]
fn an_insta360_pair_opens_with_both_lenses_merged_audio_and_seeking() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_PAIR);
        assert_merged_and_playing(&f, &info);
        assert!(info.tracks.iter().any(|t| t.kind == TrackKind::Audio), "{:?}", info.tracks);
        assert_eq!(f.player.mpv_property("lavfi-complex").unwrap(), "[vid1][vid2]hstack[vo];[aid1]anull[ao]");
        assert_eq!(f.player.mpv_property("hwdec").unwrap(), "d3d12va-copy,auto-copy-safe");
        assert_eq!(f.player.mpv_property("current-tracks/audio/id").unwrap(), "1");
        f.player.shutdown();
    });
}

#[test]
fn opening_the_second_file_of_a_pair_plays_the_first_with_the_same_identity() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_PAIR_SECOND);
        assert_merged_and_playing(&f, &info);
        assert_eq!(Path::new(&info.path), sample(INSTA_PAIR), "mpv plays the _00_ file");
        // The playlist holds the pair once, as the _00_ file.
        let list = f.player.playlist().expect("playlist");
        assert_eq!(list.current(), Some(sample(INSTA_PAIR).as_path()));
        assert!(!list.items().contains(&sample(INSTA_PAIR_SECOND)));
        f.player.shutdown();
    });
}

#[test]
fn a_file_with_two_video_tracks_opens_merged() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_TWO_TRACKS);
        assert_merged_and_playing(&f, &info);
        assert_eq!(f.player.mpv_property("external-files").unwrap_or_default(), "");
        f.player.shutdown();
    });
}

#[test]
fn a_dji_osv_file_opens_merged_with_audio_and_seeking() {
    if !sample_or_skip(OSV_SAMPLE) {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, OSV_SAMPLE);
        assert_merged_and_playing(&f, &info);
        assert!(info.tracks.iter().any(|t| t.kind == TrackKind::Audio), "{:?}", info.tracks);
        assert_eq!(f.player.mpv_property("lavfi-complex").unwrap(), "[vid1][vid2]hstack[vo];[aid1]anull[ao]");
        assert_eq!(f.player.mpv_property("hwdec").unwrap(), "d3d12va-copy,auto-copy-safe");
        assert_eq!(info.projection.lenses.map(|d| d.level), Some(None));
        f.player.shutdown();
    });
}

#[test]
fn an_insta360_preview_opens_without_a_filter_graph() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_LRV);
        assert_merged_and_playing(&f, &info);
        assert_eq!(f.player.mpv_property("lavfi-complex").unwrap_or_default(), "");
        assert_eq!(f.player.mpv_property("hwdec").unwrap(), "auto-safe");
        f.player.shutdown();
    });
}

#[test]
fn a_pair_with_a_missing_file_plays_one_lens_and_says_so() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_LONE);
        assert_eq!(played_size(&f), (1920, 960), "the lens image is padded to the width of two");
        assert!(info.insta360_missing_twin);
        assert_eq!(info.projection.kind, ProjectionKind::DualFisheye);
        wait_for(10, "playback advances", || f.player.state().position > 0.3);
        f.player.shutdown();
    });
}

#[test]
fn files_opened_after_an_insta360_one_get_no_leftover_options() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_PAIR);
        assert_eq!(played_size(&f), (1920, 960));
        let info2 = open_and_wait(&f, "h264-1080p.mp4");
        assert_eq!((info2.video_width, info2.video_height), (1920, 1080));
        assert!(!info2.insta360_missing_twin);
        assert_eq!(info2.projection.kind, ProjectionKind::Flat);
        wait_for(10, "first frame of the normal file", || f.player.mpv_property("video-params/h").is_ok_and(|h| h == "1080"));
        assert_eq!(f.player.mpv_property("lavfi-complex").unwrap_or_default(), "");
        assert_eq!(f.player.mpv_property("external-files").unwrap_or_default(), "");
        assert_eq!(f.player.mpv_property("hwdec").unwrap(), "auto-safe");
        assert!(info.tracks.iter().any(|t| t.kind == TrackKind::Audio));
        assert!(info2.tracks.iter().all(|t| !t.external));
        f.player.shutdown();
    });
}

#[test]
fn the_hardware_decoding_setting_picks_the_copy_variant_or_software_for_merged_files() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |c| c.settings.hardware_decoding = false);
        open_and_wait(&f, INSTA_PAIR);
        assert_eq!(played_size(&f), (1920, 960));
        assert_eq!(f.player.mpv_property("hwdec").unwrap(), "no");
        let _ = open_and_wait(&f, "h264-1080p.mp4");
        assert_eq!(f.player.mpv_property("hwdec").unwrap(), "no");
        f.player.shutdown();
    });
}

#[test]
fn paths_with_option_separators_still_merge() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let odd = dir.path().join("a,b;[c]=d %5%");
        std::fs::create_dir(&odd).unwrap();
        let first = odd.join("VID_20990101_000000_00_001.insv");
        std::fs::copy(sample(INSTA_PAIR), &first).unwrap();
        std::fs::copy(sample(INSTA_PAIR_SECOND), odd.join("VID_20990101_000000_10_001.insv")).unwrap();
        let f = start(&dll, |_| {});
        f.player.open(&first).unwrap();
        wait_for(20, "file loaded", || !f.rec.loaded.lock().unwrap().is_empty());
        assert_eq!(played_size(&f), (1920, 960));
        f.player.shutdown();
    });
}

#[test]
fn choosing_another_audio_track_does_not_disturb_a_merged_file() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_PAIR);
        assert_eq!(played_size(&f), (1920, 960));
        // The audio of the other file is not offered, and asking for it changes nothing.
        assert!(info.tracks.iter().all(|t| !(t.external && t.kind == TrackKind::Audio)), "{:?}", info.tracks);
        f.player.select_audio(2).unwrap();
        let at = f.player.state().position;
        wait_for(10, "playback goes on", || f.player.state().position > at + 0.3);
        assert_eq!(f.player.mpv_property("current-tracks/audio/id").unwrap(), "1");
        assert!(f.rec.errors.lock().unwrap().is_empty());
        f.player.shutdown();
    });
}

#[test]
fn deciding_how_to_open_an_insta360_file_takes_well_under_a_frame() {
    if !insta_samples_present() {
        return;
    }
    let path = sample(INSTA_PAIR);
    let t = Instant::now();
    for _ in 0..20 {
        assert!(lanterna_core::insta360::inspect(&path).is_some());
    }
    let each = t.elapsed() / 20;
    eprintln!("insta360::inspect of a pair: {each:?}");
    assert!(each < Duration::from_millis(50), "{each:?}");
}

#[test]
fn changing_hardware_decoding_while_a_merged_file_plays_reaches_the_next_file() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, INSTA_PAIR);
        assert_eq!(played_size(&f), (1920, 960));
        let s = Settings {
            audio_languages: vec!["en".into()],
            subtitle_languages: vec!["it".into()],
            hardware_decoding: false,
            ..Settings::default()
        };
        f.player.update_settings(s).unwrap();
        open_and_wait(&f, "h264-1080p.mp4");
        assert_eq!(f.player.mpv_property("hwdec").unwrap(), "no");
        f.player.shutdown();
    });
}

// --- Insta360 files: seek-bar thumbnails --------------------------------------------------------------

/// (width, height) from the first start-of-frame marker of a JPEG.
fn jpeg_size(bytes: &[u8]) -> (u32, u32) {
    let mut i = 2;
    while i + 9 < bytes.len() {
        assert_eq!(bytes[i], 0xFF, "not a JPEG marker at {i}");
        let marker = bytes[i + 1];
        let len = usize::from(u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]));
        if (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker) {
            let h = u32::from(u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]));
            let w = u32::from(u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]));
            return (w, h);
        }
        i += 2 + len;
    }
    panic!("no frame header");
}

#[test]
fn insta360_thumbnails_show_a_cropped_16_9_picture_instead_of_the_raw_circles() {
    if !insta_samples_present() {
        return;
    }
    run(120, |dll| {
        let lib = MpvLib::load(&dll).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let generator = ThumbnailGenerator::new(lib, cache.path()).unwrap();
        for name in [INSTA_PAIR, INSTA_PAIR_SECOND, INSTA_TWO_TRACKS, INSTA_LRV] {
            let thumb = generator.thumbnail_at(&sample(name), 0.0).unwrap();
            assert_eq!(jpeg_size(&std::fs::read(&thumb).unwrap()), (320, 180), "{name}");
        }
        // A plain video keeps its own shape.
        let plain = generator.thumbnail_at(&sample("h264-1080p.mp4"), 0.0).unwrap();
        assert_eq!(jpeg_size(&std::fs::read(&plain).unwrap()), (320, 180));
    });
}

#[test]
fn a_pair_whose_second_file_is_unreadable_plays_one_lens_with_the_matching_geometry() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("VID_20990101_000000_00_001.insv");
        std::fs::copy(sample(INSTA_PAIR), &first).unwrap();
        std::fs::write(dir.path().join("VID_20990101_000000_10_001.insv"), b"not an mp4").unwrap();
        let f = start(&dll, |_| {});
        f.player.open(&first).unwrap();
        wait_for(20, "file loaded", || !f.rec.loaded.lock().unwrap().is_empty());
        let info = f.rec.loaded.lock().unwrap()[0].clone();
        assert_eq!(played_size(&f), (1920, 960));
        assert!(info.insta360_missing_twin);
        assert_eq!(info.projection.kind, ProjectionKind::DualFisheye);
        f.player.shutdown();
    });
}

#[test]
fn a_slow_pc_switches_to_the_lrv_next_to_the_file_and_keeps_the_original_identity() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_PAIR);
        assert_merged_and_playing(&f, &info);
        assert!(!info.insta360_preview);
        f.player.set_view(40.0, 10.0, 80.0).unwrap();
        let view = f.player.view();
        f.player.seek_absolute(1.0).unwrap();
        wait_for(10, "seek lands", || (f.player.state().position - 1.0).abs() < 0.5);
        f.player.simulate_slow_playback();
        wait_for(20, "preview loaded", || f.rec.loaded.lock().unwrap().len() == 2);
        let preview = f.rec.loaded.lock().unwrap()[1].clone();
        assert!(preview.insta360_preview && !preview.insta360_missing_twin);
        assert_eq!(preview.path, info.path, "identity of the original");
        assert_eq!(preview.projection.kind, ProjectionKind::DualFisheye);
        assert_eq!((preview.video_width, preview.video_height), (info.video_width, info.video_height));
        assert_eq!(preview.resume_position, None);
        wait_for(20, "first frame of the preview", || f.player.mpv_property("video-params/w").is_ok());
        assert!(f.player.mpv_property("path").unwrap().contains("LRV_"), "the preview file is the one playing");
        assert_eq!(f.player.mpv_property("lavfi-complex").unwrap_or_default(), "");
        assert_eq!(f.player.state().path.as_deref(), Some(info.path.as_str()));
        assert_eq!(f.player.view(), view, "same view direction");
        wait_for(10, "playback goes on from the same position", || f.player.state().position > 0.8);
        assert_eq!(f.rec.slow_notices.load(Ordering::SeqCst), 0);
        assert!(f.rec.errors.lock().unwrap().is_empty(), "{:?}", f.rec.errors.lock().unwrap());
        // Checked once: another forced decision on the preview does nothing.
        f.player.simulate_slow_playback();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(f.rec.loaded.lock().unwrap().len(), 2);
        f.player.shutdown();
    });
}

/// The three files of the pair sample and its preview, copied into a fresh folder.
fn insta_folder_with_preview() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for n in [INSTA_PAIR, INSTA_PAIR_SECOND, INSTA_LRV] {
        std::fs::copy(sample(n), dir.path().join(Path::new(n).file_name().unwrap())).unwrap();
    }
    dir
}

#[test]
fn a_preview_that_cannot_load_falls_back_to_the_original_at_the_same_position_and_says_so_once() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let dir = insta_folder_with_preview();
        let f = start(&dll, |_| {});
        f.player.open(&dir.path().join("VID_20990101_000000_00_001.insv")).unwrap();
        wait_for(20, "file loaded", || !f.rec.loaded.lock().unwrap().is_empty());
        let info = f.rec.loaded.lock().unwrap()[0].clone();
        assert_merged_and_playing(&f, &info);
        // Paused at a known place, so "the same position" can be checked exactly.
        f.player.set_paused(true).unwrap();
        f.player.seek_absolute(1.0).unwrap();
        wait_for(10, "paused at one second", || (f.player.state().position - 1.0).abs() < 0.05);
        let restarts = f.rec.restarts.load(Ordering::SeqCst);
        // The preview was found when the file was opened; it is gone when it is needed.
        std::fs::remove_file(dir.path().join("LRV_20990101_000000_11_001.insv")).unwrap();
        f.player.simulate_slow_playback();
        wait_for(20, "the original loaded again", || f.rec.loaded.lock().unwrap().len() == 2);
        let again = f.rec.loaded.lock().unwrap()[1].clone();
        assert!(!again.insta360_preview);
        assert_eq!(again.path, info.path);
        assert_eq!(again.resume_position, None);
        wait_for(10, "the slow-playback notice", || f.rec.slow_notices.load(Ordering::SeqCst) == 1);
        assert_eq!(played_size(&f), (1920, 960), "the merged original plays");
        wait_for(10, "first frame of the original again", || f.rec.restarts.load(Ordering::SeqCst) > restarts);
        let position = f.player.state().position;
        assert!((position - 1.0).abs() < 0.1, "the original starts again at {position}, not at one second");
        let errors = f.rec.errors.lock().unwrap().clone();
        assert!(errors.is_empty(), "{errors:?}");
        assert!(!f.rec.eof.lock().unwrap().contains(&EndReason::Error));
        // Neither a second preview attempt nor a second notice, whoever asks.
        f.player.simulate_slow_playback();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(f.rec.loaded.lock().unwrap().len(), 2);
        assert_eq!(f.rec.slow_notices.load(Ordering::SeqCst), 1);
        f.player.shutdown();
    });
}

#[test]
fn a_slow_verdict_about_a_file_that_was_replaced_is_dropped() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_PAIR);
        assert_merged_and_playing(&f, &info);
        let old = f.player.file_generation();
        let next = open_and_wait(&f, INSTA_TWO_TRACKS);
        assert_merged_and_playing(&f, &next);
        // The late verdict is about the pair, which has a preview: it must neither switch the two-track
        // file to it nor give a notice.
        f.player.simulate_slow_playback_of(old);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(f.rec.loaded.lock().unwrap().len(), 2, "no preview switch");
        assert_eq!(f.rec.slow_notices.load(Ordering::SeqCst), 0);
        assert_ne!(f.player.mpv_property("lavfi-complex").unwrap_or_default(), "");
        f.player.shutdown();
    });
}

#[test]
fn casting_describes_the_original_while_the_preview_plays() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_PAIR);
        assert_merged_and_playing(&f, &info);
        let original = f.player.cast_media().unwrap();
        f.player.simulate_slow_playback();
        wait_for(20, "preview loaded", || f.rec.loaded.lock().unwrap().len() == 2);
        wait_for(20, "first frame of the preview", || f.player.mpv_property("path").is_ok_and(|p| p.contains("LRV_")));
        assert_eq!(f.player.cast_media().unwrap(), original);
        // A subtitle added on the preview is cast with the id the preview gives it.
        f.player.add_subtitle_file(&sample("subs.ass")).unwrap();
        wait_for(10, "external subtitle selected", || f.player.state().subtitle_track.is_some());
        let sid = f.player.state().subtitle_track.unwrap();
        let media = f.player.cast_media().unwrap();
        assert_eq!(media.video, original.video, "still the original");
        let sub = media.subtitles.iter().find(|s| s.id == sid).expect("the added subtitle");
        assert!(sub.external && sub.external_path.as_deref().is_some_and(|p| p.ends_with("subs.ass")), "{sub:?}");
        f.player.shutdown();
    });
}

#[test]
fn the_speed_watch_looks_again_when_playback_resumes_after_the_end() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_TWO_TRACKS);
        assert_merged_and_playing(&f, &info);
        wait_for(10, "watching", || f.player.speed_watch_running());
        wait_for(20, "the end of the file", || !f.rec.eof.lock().unwrap().is_empty());
        wait_for(5, "the watch rests at the end", || !f.player.speed_watch_running());
        f.player.seek_absolute(0.5).unwrap();
        wait_for(10, "watching again after the seek back", || f.player.speed_watch_running());
        // A second end (mpv pauses at the end of a file) and a second seek back: the same again.
        f.player.set_paused(false).unwrap();
        wait_for(20, "the watch rests at the second end", || !f.player.speed_watch_running());
        f.player.seek_absolute(0.5).unwrap();
        wait_for(10, "watching again after the second seek back", || f.player.speed_watch_running());
        f.player.shutdown();
    });
}

#[test]
fn opening_the_second_file_of_a_pair_whose_first_file_is_unusable_makes_it_the_playlist_entry() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("VID_20990101_000000_00_001.insv"), b"not an mp4").unwrap();
        let second = dir.path().join("VID_20990101_000000_10_001.insv");
        std::fs::copy(sample(INSTA_PAIR_SECOND), &second).unwrap();
        let f = start(&dll, |_| {});
        f.player.open(&second).unwrap();
        wait_for(20, "file loaded", || !f.rec.loaded.lock().unwrap().is_empty());
        let info = f.rec.loaded.lock().unwrap()[0].clone();
        assert_eq!(Path::new(&info.path), second, "the file that plays");
        let list = f.player.playlist().expect("playlist");
        assert_eq!(list.current(), Some(second.as_path()), "the entry is the file that plays");
        f.player.shutdown();
    });
}

#[test]
fn selecting_a_playlist_entry_keeps_the_entry_equal_to_the_file_that_plays() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        // A pair opened from its `_10_` file while its `_00_` file is unusable: the entry names `_10_`.
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("VID_20990101_000000_00_001.insv");
        std::fs::write(&first, b"not an mp4").unwrap();
        let second = dir.path().join("VID_20990101_000000_10_001.insv");
        std::fs::copy(sample(INSTA_PAIR_SECOND), &second).unwrap();
        let other = dir.path().join("VID_20990101_000001_00_002.insv");
        std::fs::copy(sample(INSTA_TWO_TRACKS), &other).unwrap();
        let f = start(&dll, |_| {});
        f.player.open(&second).unwrap();
        wait_for(20, "file loaded", || !f.rec.loaded.lock().unwrap().is_empty());
        let rows = f.player.playlist().expect("playlist").items().to_vec();
        let row_of = |p: &Path| rows.iter().position(|r| r == p).expect("the row");
        assert!(f.player.play_playlist_item(row_of(&other), &other).unwrap());
        wait_for(20, "other file loaded", || f.rec.loaded.lock().unwrap().len() == 2);
        // The `_00_` file can be used now: selecting the `_10_` row plays it, and the entry says so.
        std::fs::copy(sample(INSTA_PAIR), &first).unwrap();
        assert!(f.player.play_playlist_item(row_of(&second), &second).unwrap());
        wait_for(20, "the pair loaded again", || f.rec.loaded.lock().unwrap().len() == 3);
        let info = f.rec.loaded.lock().unwrap()[2].clone();
        let list = f.player.playlist().expect("playlist");
        assert_eq!(Path::new(&info.path), first, "the file that plays");
        assert_eq!(list.current(), Some(first.as_path()), "the entry is the file that plays");
        f.player.shutdown();
    });
}

#[test]
fn the_preview_keeps_the_a_b_loop_and_the_added_subtitles() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |c| c.settings.subtitle_mode = SubtitleMode::Off);
        let info = open_and_wait(&f, INSTA_PAIR);
        wait_for(10, "first frame", || f.rec.restarts.load(Ordering::SeqCst) != 0);
        assert!(f.player.set_ab_loop(&info.path, Some((0.5, 2.5))).unwrap());
        f.player.add_subtitle_file(&sample("subs.ass")).unwrap();
        wait_for(10, "external subtitle selected", || f.player.state().subtitle_track.is_some());
        f.player.simulate_slow_playback();
        wait_for(20, "preview loaded", || f.rec.loaded.lock().unwrap().len() == 2);
        assert!(f.rec.loaded.lock().unwrap()[1].insta360_preview);
        let prop = |name| f.player.mpv_property(name).unwrap_or_default();
        wait_for(10, "subtitle file added again", || prop("track-list").contains("subs.ass"));
        assert!(prop("path").contains("LRV_"));
        assert_eq!(prop("ab-loop-a").parse::<f64>().ok(), Some(0.5));
        assert_eq!(prop("ab-loop-b").parse::<f64>().ok(), Some(2.5));
        wait_for(10, "the subtitle is selected again", || f.player.state().subtitle_track.is_some());
        f.player.shutdown();
    });
}

#[test]
fn a_slow_pc_without_an_lrv_keeps_playing_the_full_file_and_says_so() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_TWO_TRACKS);
        assert_merged_and_playing(&f, &info);
        f.player.simulate_slow_playback();
        wait_for(10, "notice", || f.rec.slow_notices.load(Ordering::SeqCst) == 1);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(f.rec.loaded.lock().unwrap().len(), 1, "no reload");
        assert_ne!(f.player.mpv_property("lavfi-complex").unwrap_or_default(), "");
        f.player.shutdown();
    });
}

#[test]
fn files_that_are_not_merged_are_never_judged_slow() {
    if !insta_samples_present() {
        return;
    }
    run(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, INSTA_LRV);
        assert_merged_and_playing(&f, &info);
        f.player.simulate_slow_playback();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(f.rec.slow_notices.load(Ordering::SeqCst), 0);
        assert_eq!(f.rec.loaded.lock().unwrap().len(), 1);
        f.player.shutdown();
    });
}
