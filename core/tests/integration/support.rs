//! Helpers shared by the player test files: the recorder, the fixture and polling.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::common::paths::sample;
use crate::common::poll::poll_until;
use lanterna_core::engine::mpv::blocking_calls_since_event;
use lanterna_core::image::save::{EditError, Saved};
use lanterna_core::{
    EditEnd, EndReason, MediaInfo, PlaybackState, Player, PlayerConfig, PlayerListener, Projection,
    ResumeRules, Settings, Track,
};

#[derive(Default)]
pub struct Recorder {
    pub loaded: Mutex<Vec<MediaInfo>>,
    /// For each loaded file, how often the core waited for mpv between FILE_LOADED and the call.
    pub loaded_after_calls: Mutex<Vec<u32>>,
    pub eof: Mutex<Vec<EndReason>>,
    pub errors: Mutex<Vec<String>>,
    /// The files of a selection that gave way to the next one.
    pub skipped: Mutex<Vec<String>>,
    pub states: AtomicUsize,
    pub restarts: AtomicUsize,
    /// Everything the listener saw, in order, with the time of the call.
    pub log: Mutex<Vec<(Instant, Ev)>>,
    pub tracks_changed: Mutex<Vec<Vec<Track>>>,
    pub projections: Mutex<Vec<Projection>>,
    pub slow_notices: AtomicUsize,
    /// What the listener heard of the HDR rendering of the picture, in order.
    pub hdr_changes: Mutex<Vec<bool>>,
    /// What the listener heard of the turn of a photo written to its file, in order.
    pub rotation_saved: Mutex<Vec<bool>>,
    /// What the photo editor told, in order: the picture was read, a save ended, it closed by itself.
    pub edit_ready: Mutex<Vec<bool>>,
    pub edit_saved: Mutex<Vec<Result<Saved, EditError>>>,
    pub edit_ended: Mutex<Vec<EditEnd>>,
    /// What the listener heard of a Blender file being prepared, in order.
    pub preparing: Mutex<Vec<bool>>,
    /// The 3D models that could not be opened in the background: the feature, or none for a damaged file.
    pub model_refused: Mutex<Vec<Option<String>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ev {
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
        self.loaded_after_calls
            .lock()
            .unwrap()
            .push(blocking_calls_since_event());
        self.loaded.lock().unwrap().push(info);
    }
    fn on_end_of_file(&self, reason: EndReason) {
        self.eof.lock().unwrap().push(reason);
    }
    fn on_error(&self, message: String) {
        self.errors.lock().unwrap().push(message);
    }
    fn on_file_skipped(&self, message: String) {
        self.skipped.lock().unwrap().push(message);
    }
    fn on_playback_restarted(&self) {
        self.log
            .lock()
            .unwrap()
            .push((Instant::now(), Ev::Restarted));
        self.restarts.fetch_add(1, Ordering::SeqCst);
    }
    fn on_tracks_changed(&self, tracks: Vec<Track>) {
        self.log
            .lock()
            .unwrap()
            .push((Instant::now(), Ev::TracksChanged));
        self.tracks_changed.lock().unwrap().push(tracks);
    }
    fn on_projection_changed(&self, projection: Projection) {
        self.projections.lock().unwrap().push(projection);
    }
    fn on_slow_playback(&self) {
        self.slow_notices.fetch_add(1, Ordering::SeqCst);
    }
    fn on_hdr_picture_changed(&self, shown: bool) {
        self.hdr_changes.lock().unwrap().push(shown);
    }
    fn on_picture_rotation_saved(&self, written: bool) {
        self.rotation_saved.lock().unwrap().push(written);
    }
    fn on_edit_ready(&self, result: Result<(), EditError>) {
        self.edit_ready.lock().unwrap().push(result.is_ok());
    }
    fn on_edit_saved(&self, result: Result<Saved, EditError>) {
        self.edit_saved.lock().unwrap().push(result);
    }
    fn on_edit_ended(&self, reason: EditEnd) {
        self.edit_ended.lock().unwrap().push(reason);
    }
    fn on_file_preparing(&self, preparing: bool) {
        self.preparing.lock().unwrap().push(preparing);
    }
    fn on_model_refused(&self, feature: Option<String>) {
        self.model_refused.lock().unwrap().push(feature);
    }
}

pub struct Fixture {
    pub player: Arc<Player>,
    pub rec: Arc<Recorder>,
    pub data: tempfile::TempDir,
}

pub fn start(dll: &Path, tweak: impl FnOnce(&mut PlayerConfig)) -> Fixture {
    let data = tempfile::tempdir().unwrap();
    let mut cfg = PlayerConfig::new(dll.to_path_buf(), data.path().to_path_buf());
    cfg.settings.audio_languages = vec!["en".into()];
    cfg.settings.subtitle_languages = vec!["it".into()];
    tweak(&mut cfg);
    let rec = Arc::new(Recorder::default());
    let player = Player::new(cfg, rec.clone()).expect("player");
    Fixture { player, rec, data }
}

pub fn open_and_wait(f: &Fixture, name: &str) -> MediaInfo {
    let before = f.rec.loaded.lock().unwrap().len();
    f.player.open(&sample(name, true)).unwrap();
    wait_for(20, "file loaded", || {
        f.rec.loaded.lock().unwrap().len() > before
    });
    f.rec.loaded.lock().unwrap().last().unwrap().clone()
}

pub fn settings_of(_f: &Fixture, tweak: impl FnOnce(&mut Settings)) -> Settings {
    let mut s = Settings {
        audio_languages: vec!["en".into()],
        subtitle_languages: vec!["it".into()],
        ..Settings::default()
    };
    tweak(&mut s);
    s
}

// --- 360 degree video ---------------------------------------------------------------------------

pub fn wait_for(secs: u64, what: &str, cond: impl FnMut() -> bool) {
    if !poll_until(Duration::from_secs(secs), Duration::from_millis(20), cond) {
        panic!("timed out waiting for: {what}");
    }
}

/// Resume rules of most resume tests: a position past 5 s is kept until 3 s before the end.
pub const TEST_RESUME_RULES: ResumeRules = ResumeRules {
    min_duration: 0.0,
    min_position: 5.0,
    end_margin: 3.0,
    max_fraction: 0.95,
};

/// A config over `data` that saves and restores positions under `rules`.
pub fn resume_config(dll: &Path, data: &Path, rules: ResumeRules) -> PlayerConfig {
    let mut cfg = PlayerConfig::new(dll.to_path_buf(), data.to_path_buf());
    cfg.resume_rules = rules;
    cfg
}

/// A player over `cfg` with a fresh recorder.
pub fn start_player(cfg: PlayerConfig) -> (Arc<Player>, Arc<Recorder>) {
    let rec = Arc::new(Recorder::default());
    (Player::new(cfg, rec.clone()).unwrap(), rec)
}

/// A mono 8-bit WAV of `secs` seconds of silence: a real file mpv plays to its end.
pub fn wav(secs: u32) -> Vec<u8> {
    let data = 8000 * secs;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&8000u32.to_le_bytes());
    out.extend_from_slice(&8000u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    out.resize(out.len() + data as usize, 0x80);
    out
}
