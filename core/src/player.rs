//! High-level player: owns an `Mpv`, an event thread, playback state, track choice,
//! resume positions and the folder playlist.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::formats::MediaKind;
use crate::insta360_open;
use crate::insta360_speed::{Sample, Verdict, Window};
use crate::mpv::{EndFileReason, GlRenderCallbacks, GlRenderContext, Mpv, MpvEvent, MpvFormat, MpvLib, MpvNode};
use crate::playlist::{FolderPlaylist, Repeat};
use crate::horizon::UpTrack;
use crate::projection::{self, Projection, ProjectionKind, ProjectionOverride, Rotation, level_rotation};
use crate::resume::{AUDIO_MIN_RESUME_DURATION, FilePrefs, ResumeRules, ResumeStore, SubtitleTrackChoice};
use crate::settings::Settings;
use crate::tracks::{TrackChoice, TrackPrefs, choose_tracks_with_file_prefs};
use crate::view360::ViewState;
use crate::view360::{self, FORCED_OPTIONS, shader_opts};
pub use crate::tracks::{Track, TrackKind};
use crate::util::file_key;

const HOOK_PRELOADED: &str = "on_preloaded";
const HOOK_ID: u64 = 1000;
/// Longest the `on_preloaded` hook waits for the projection detection of a file (normally done long before).
const DETECT_TIMEOUT: Duration = Duration::from_secs(3);

/// Seconds between periodic resume saves while playing.
const SAVE_INTERVAL: Duration = Duration::from_secs(15);
/// How long a just-applied resume seek protects the stored position from being overwritten.
const RESUME_GUARD: Duration = Duration::from_secs(3);

const DIALOGUE_FILTER_LABEL: &str = "@lanterna-dialogue";
/// Compression and limiting for clearer dialogue. Still needs a listening test.
const DIALOGUE_COMPRESSOR: &str = "@lanterna-dialogue:lavfi=[acompressor=threshold=0.125:ratio=4:attack=10:release=100:makeup=2,\
    alimiter=limit=0.95:level=false:latency=true]";
/// Centre-weighted stereo downmix with compression and limiting. Still needs a listening test.
const DIALOGUE_STEREO_DOWNMIX: &str = "@lanterna-dialogue:lavfi=[\
    pan=stereo|FL=FC+0.30*FL+0.30*BL+0.30*SL|FR=FC+0.30*FR+0.30*BR+0.30*SR,\
    acompressor=threshold=0.125:ratio=4:attack=10:release=100:makeup=2,alimiter=limit=0.95:level=false:latency=true]";

const AUDIO_SOURCE_CHANNELS: &str = "audio-params/channel-count";
const AUDIO_OUTPUT_CHANNELS: &str = "audio-out-params/channel-count";

/// Everything needed to start a player.
#[derive(Debug, Clone)]
pub struct PlayerConfig {
    /// Path of `libmpv-2.dll` (or the platform equivalent).
    pub libmpv_path: PathBuf,
    /// Native window to render into. `None` runs headless (`vo=null`, `ao=null`).
    pub wid: Option<i64>,
    /// Extra mpv options, applied last (they override the defaults).
    pub mpv_options: Vec<(String, String)>,
    pub settings: Settings,
    /// Profile data directory for `resume.json`, `recent.json` and the shader cache.
    pub data_dir: PathBuf,
    /// Thresholds for resuming a stored position.
    pub resume_rules: ResumeRules,
    /// Draw through libmpv's render API instead of a native window (`vo=libmpv`, no `wid`). The
    /// host then calls [`Player::attach_gl_renderer`] and [`Player::render_frame`]. Needed on
    /// macOS, where mpv ignores `wid`. Off by default; `wid` is ignored when this is on.
    pub render_api: bool,
}

impl PlayerConfig {
    pub fn new(libmpv_path: PathBuf, data_dir: PathBuf) -> PlayerConfig {
        PlayerConfig {
            libmpv_path,
            wid: None,
            mpv_options: Vec::new(),
            settings: Settings::default(),
            data_dir,
            resume_rules: ResumeRules::default(),
            render_api: false,
        }
    }
}

/// Why playback of a file ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    Eof,
    Error,
    Quit,
}

/// Snapshot of the player, delivered to the listener whenever something changes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlaybackState {
    pub path: Option<String>,
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub audio_track: Option<i64>,
    pub subtitle_track: Option<i64>,
    pub eof_reached: bool,
    pub buffering: bool,
    /// Absolute time (seconds) up to which the demuxer has the file buffered. Changes smaller than
    /// half a second are not reported, so a UI is not woken up for every packet read.
    pub buffered: f64,
}

/// A chapter of the current file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub title: String,
    pub start: f64,
}

/// Facts about the file that was just loaded.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaInfo {
    pub path: String,
    pub duration: f64,
    pub title: Option<String>,
    /// Based on the actual tracks. Cover images do not count as video.
    pub kind: MediaKind,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// 0 when the file has no video.
    pub video_width: u32,
    pub video_height: u32,
    /// Effective orientation (file metadata plus the user's rotation), in clockwise degrees.
    pub video_rotation: u32,
    pub tracks: Vec<Track>,
    pub chapters: Vec<Chapter>,
    /// Set when playback is resuming from a stored position (seconds).
    pub resume_position: Option<f64>,
    /// How the video is drawn: [`Projection::flat`] for ordinary videos, the spherical metadata of
    /// the file for 360 ones (`kind` tells the shell whether the player renders it).
    pub projection: Projection,
    /// An Insta360 pair whose other lens file (`_10_` next to the `_00_` one, or the reverse) is not
    /// on disk or cannot be used: the 360 view shows one lens and black for the other, so a shell
    /// can name the file.
    pub insta360_missing_twin: bool,
    /// A file with two video tracks whose second track cannot be used (a pair with a missing or
    /// unusable twin file is `insta360_missing_twin`): the 360 view shows one lens and black for the
    /// other.
    pub insta360_missing_lens: bool,
    /// The file is playing as its low-resolution LRV preview because this PC could not play the
    /// original in real time. `path` (and everything keyed by it) stays the original's.
    pub insta360_preview: bool,
    /// When the core received mpv's FILE_LOADED event, before any listener work. Use this (not
    /// the time the callback runs on a UI thread) as the real load point.
    pub loaded_at: Instant,
}

/// How exact a seek has to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeekPrecision {
    /// mpv's default for absolute seeks (exact whenever it is cheap).
    Default,
    /// Nearest keyframe: fast, for scrubbing.
    Keyframes,
    /// Frame-exact: slower, for the final position of a scrub.
    Exact,
}

impl SeekPrecision {
    fn flags(self) -> &'static str {
        match self {
            SeekPrecision::Default => "absolute",
            SeekPrecision::Keyframes => "absolute+keyframes",
            SeekPrecision::Exact => "absolute+exact",
        }
    }
}

/// What the host provides to the OpenGL render API (see [`Player::attach_gl_renderer`]).
/// Methods may be called from any thread.
pub trait RenderHost: Send + Sync {
    /// Address of the OpenGL function `name` (for example via `dlsym`), or 0 when it does not
    /// exist. Called on the thread that attaches the renderer, with the GL context current.
    fn get_proc_address(&self, name: String) -> u64;
    /// A new video frame is ready, or the picture must be drawn again without one (the level of a
    /// 360 view moved, see [`Player::sphere_view`]): schedule a redraw on the GL thread, which then
    /// calls [`Player::render_frame`]. Called by libmpv or the player from an arbitrary thread; it
    /// must return quickly and must not render, call into the player, or block on the GL thread.
    fn on_frame_ready(&self);
}

/// Receives player events. Methods run on the player's event thread: keep them short and
/// marshal to the UI thread. A panic inside a method is caught and logged.
pub trait PlayerListener: Send + Sync {
    fn on_state_changed(&self, state: PlaybackState);
    fn on_file_loaded(&self, info: MediaInfo);
    fn on_end_of_file(&self, reason: EndReason);
    fn on_error(&self, message: String);
    /// Playback (re)started after loading or seeking; the first call after `on_file_loaded`
    /// means the first frame is on screen. Optional.
    fn on_playback_restarted(&self) {}
    /// The track list of the loaded file changed (for example after `add_subtitle_file`). Never
    /// called before `on_file_loaded` for the same file. Optional.
    fn on_tracks_changed(&self, _tracks: Vec<Track>) {}
    /// The projection in use changed after loading (`Player::set_projection`). Optional.
    fn on_projection_changed(&self, _projection: Projection) {}
    /// An Insta360 file plays slowly on this PC and has no LRV preview to fall back to: it keeps
    /// playing in full quality. Optional.
    fn on_slow_playback(&self) {}
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn guarded<F: FnOnce()>(what: &str, f: F) {
    if catch_unwind(AssertUnwindSafe(f)).is_err() {
        log::error!("listener panicked in {what}");
    }
}

#[derive(Default)]
struct FileCtx {
    playlist: Option<FolderPlaylist>,
    repeat: Repeat,
    shuffle: bool,
    key: Option<String>,
    /// Incremented on each load request, so work done in a superseded hook is discarded.
    generation: u64,
    loaded: bool,
    kind: Option<MediaKind>,
    /// Resume target just applied; saves are skipped until the position gets there.
    guard: Option<(f64, Instant)>,
    seek_flag: bool,
    eof_notified: bool,
    /// Media info gathered inside the `on_preloaded` hook, consumed at FILE_LOADED.
    pending: Option<MediaInfo>,
    /// Tracks selected in the hook. mpv emits no `aid`/`sid` change when the value equals the
    /// previous file's, so the state is set from this at FILE_LOADED.
    chosen: Option<TrackChoice>,
    /// Last track list known to the listener.
    tracks: Vec<Track>,
    /// Latest `track-list` seen from mpv for the current file (`None` until the first update).
    observed_tracks: Option<Vec<Track>>,
    /// Result of the projection detection started by `load` (taken by the `on_preloaded` hook).
    detect: Option<Receiver<Option<Projection>>>,
    /// What `load_file` decided for an Insta360 file (all false/None for any other file).
    insta: InstaFile,
    /// `hardware_decoding` changed while a merged file played, whose `hwdec` is a per-file option
    /// mpv puts back at the end of the file: the next ordinary file sets the new value again.
    hwdec_resync: bool,
    /// Watches a merged Insta360 file while it plays, for a PC that cannot play it in real time.
    watch: Option<SpeedWatch>,
    /// The `_00_` (or single) file of the merged Insta360 file that is loaded.
    merged_main: Option<PathBuf>,
    /// How the merged Insta360 file that is loaded was opened (also tells where its LRV preview is).
    merged_plan: Option<insta360_open::OpenPlan>,
    /// Set while the LRV preview stands in for the original.
    preview: Option<PreviewSwitch>,
    /// The LRV preview could not be loaded and the original was loaded again: the preview is not
    /// tried a second time for this file.
    preview_failed: bool,
    /// The file starts at the position the previous one had (set with `start`), so the stored
    /// resume position does not apply.
    position_carried: bool,
    /// The slow-playback notice waits for the file that was loaded again after a failed preview.
    slow_notice_pending: bool,
    /// The original was loaded again after its preview failed: it keeps the live view and
    /// projection choice, and gets back what the preview held (A-B loop, added subtitles).
    returned: Option<Returned>,
    /// The Insta360 file whose motion data levels the current one continuously (`None` for any
    /// other file).
    level_source: Option<PathBuf>,
    /// The up track of the file `(generation, path)` is to be built (taken by the event thread,
    /// which starts the loader).
    level_request: Option<(u64, PathBuf)>,
}

/// The state of a preview that failed to load, handed back to the original.
struct Returned {
    carried: Option<Carried>,
}

/// Readings of the playback clock of a merged Insta360 file.
struct SpeedWatch {
    generation: u64,
    /// The file showed its first frame: readings before it measure loading, not playback.
    started: bool,
    /// The file reached its end: nothing plays until a seek takes it back.
    ended: bool,
    window: Window,
    last_read: Option<Instant>,
    /// The last `frame-drop-count` read, kept for a reading whose property read fails.
    last_dropped: f64,
}

/// What survives the change from an Insta360 file to its LRV preview.
struct PreviewSwitch {
    /// The original file: its path is what the listener, the resume store and the playlist see.
    identity: String,
    /// Size of the original's picture, so the window does not resize.
    size: Option<(u32, u32)>,
    missing_twin: bool,
    missing_lens: bool,
    /// mpv drops it with the original file; put back once the preview has loaded.
    carried: Option<Carried>,
    /// The A-B loop and added subtitles the preview holds now (the carried ones, then the user's
    /// changes), handed back to the original if the preview fails.
    holds: Carried,
    /// How the original was opened and where it was, to load it again if the preview fails.
    original: insta360_open::OpenPlan,
    position: f64,
    /// What the casting table is told about the original (the preview's own properties describe
    /// another file). `None` when it could not be read.
    cast: Option<crate::cast::CastMedia>,
}

/// The A-B loop and the added subtitle files of the original, for its LRV preview.
#[derive(Debug, Clone, Default, PartialEq)]
struct Carried {
    ab_loop: Option<(f64, f64)>,
    subtitles: Vec<CarriedSubtitle>,
}

#[derive(Debug, Clone, PartialEq)]
struct CarriedSubtitle {
    path: String,
    title: Option<String>,
    selected: bool,
}

impl Carried {
    /// Reads what mpv holds for the file that plays.
    fn read(mpv: &Mpv) -> Self {
        let a = mpv.get_property_f64("ab-loop-a").ok();
        let b = mpv.get_property_f64("ab-loop-b").ok();
        let list = mpv.get_property_node("track-list").unwrap_or(MpvNode::None);
        Carried { ab_loop: a.zip(b), subtitles: external_subtitles(&list) }
    }

    /// Applies it to the file that has just loaded.
    fn apply(&self, mpv: &Mpv) {
        if let Some((a, b)) = self.ab_loop {
            for (name, value) in [("file-local-options/ab-loop-a", a), ("file-local-options/ab-loop-b", b)] {
                if let Err(e) = mpv.set_property_f64(name, value) {
                    log::warn!("cannot carry the A-B loop over to the preview: {e}");
                }
            }
        }
        for sub in &self.subtitles {
            let flag = if sub.selected { "select" } else { "auto" };
            let mut args = vec!["sub-add", sub.path.as_str(), flag];
            args.extend(sub.title.as_deref());
            if let Err(e) = mpv.command(&args) {
                log::warn!("cannot carry the subtitles {} over to the preview: {e}", sub.path);
            }
        }
    }
}

/// The subtitle files added to the file that plays (dropped, picked, generated or found next to it),
/// in track order.
fn external_subtitles(list: &MpvNode) -> Vec<CarriedSubtitle> {
    list.as_array()
        .unwrap_or(&[])
        .iter()
        .filter(|t| t.get("type").and_then(MpvNode::as_str) == Some("sub"))
        .filter(|t| t.get("external").and_then(MpvNode::as_bool) == Some(true))
        .filter_map(|t| {
            let path = t.get("external-filename").and_then(MpvNode::as_str).filter(|p| !p.is_empty())?;
            Some(CarriedSubtitle {
                path: path.to_string(),
                title: t.get("title").and_then(MpvNode::as_str).filter(|s| !s.is_empty()).map(str::to_string),
                selected: t.get("selected").and_then(MpvNode::as_bool).unwrap_or(false),
            })
        })
        .collect()
}

impl SpeedWatch {
    fn new(generation: u64) -> Self {
        SpeedWatch { generation, started: false, ended: false, window: Window::default(), last_read: None, last_dropped: 0.0 }
    }
}

/// How often the watch reads mpv.
const WATCH_INTERVAL: Duration = Duration::from_millis(250);

/// The Insta360 part of the current file's state.
#[derive(Debug, Default, Clone, Copy)]
struct InstaFile {
    /// Both lenses go through a filter graph: the audio track is fixed and the other file's tracks are hidden.
    merged: bool,
    missing_twin: bool,
    missing_lens: bool,
    /// Size of the merged picture.
    size: Option<(u32, u32)>,
}

impl InstaFile {
    /// The state after a load attempt: the new file's when it loaded, else the previous one's.
    fn after_load(previous: InstaFile, new: InstaFile, loaded: bool) -> InstaFile {
        if loaded { new } else { previous }
    }

    fn from_plan(plan: Option<&insta360_open::OpenPlan>) -> InstaFile {
        plan.map_or_else(InstaFile::default, |p| InstaFile { merged: p.merged, missing_twin: p.missing_twin, missing_lens: p.missing_lens, size: p.merged_size })
    }
}

/// State of the 360 degree mode (see [`crate::view360`]).
struct V360 {
    /// Manual choice for the current file (cleared when another file is loaded).
    override_: Option<ProjectionOverride>,
    /// Spherical metadata of the current file.
    detected: Option<Projection>,
    /// What is in effect: the override, else the metadata, else flat.
    projection: Projection,
    view: ViewState,
    /// The shader is on and the video options are overridden.
    active: bool,
    /// mpv options replaced by the 360 mode, restored when it ends.
    saved: Vec<(&'static str, String)>,
    /// Level dual-fisheye pictures with the camera's motion data ([`Settings::level_horizon`]).
    level: bool,
    /// The continuous level of the current file ([`crate::horizon`]), tagged with the file
    /// generation it was built for: a track of an earlier file is never applied.
    track: Option<(u64, Arc<UpTrack>)>,
    /// The level from the track at the playback time last followed (it replaces the fixed level of
    /// the projection while it is set).
    dynamic: Option<Rotation>,
}

/// The continuous level is pushed to mpv only when it turned by more than this, degrees.
const LEVEL_PUSH_DEGREES: f64 = 0.05;

impl V360 {
    /// The projection as the shader shows it: with the level from the track when there is one.
    fn shown(&self) -> Projection {
        let mut p = self.projection;
        if let (Some(level), Some(lenses)) = (self.dynamic, p.lenses.as_mut()) {
            lenses.level = Some(level);
        }
        p
    }

    /// The `glsl-shader-opts` of the current view.
    fn opts(&self) -> String {
        shader_opts(&self.view, &self.shown(), self.level)
    }

    /// The level a host projecting the picture itself applies ([`Player::sphere_view`]): the one
    /// the shader options carry.
    fn render_level(&self) -> Option<crate::projection::Rotation> {
        crate::view360::level_rotation(&self.shown(), self.level)
    }

    /// Follows the track to playback time `t` of the file `generation`: the level becomes the one
    /// of the track's up at `t` when it turned by more than [`LEVEL_PUSH_DEGREES`]. True when that
    /// changed what the shader shows (a levelled dual-fisheye picture on screen), so the view must
    /// be pushed. A track of another file, or no track, changes nothing.
    fn follow_track(&mut self, generation: u64, t: f64) -> bool {
        let Some((built_for, track)) = &self.track else { return false };
        if *built_for != generation || !t.is_finite() {
            return false;
        }
        let Some(level) = level_rotation(track.at(t)) else { return false };
        if self.dynamic.is_some_and(|before| turn_degrees(&before, &level) < LEVEL_PUSH_DEGREES) {
            return false;
        }
        self.dynamic = Some(level);
        self.active && self.level && self.projection.kind == ProjectionKind::DualFisheye
    }

    /// What is in effect: the override, else the metadata, else flat.
    fn effective(&self) -> Projection {
        match self.override_ {
            Some(o) => o.to_projection(),
            None => self.detected.unwrap_or_else(Projection::flat),
        }
    }

    /// The track built for file `generation` arrived while file `current` plays, at playback time
    /// `t`: it is kept and followed unless it belongs to another file. A file without a fixed level
    /// takes the track's level as its own (see [`V360::level_from_track`]).
    fn adopt_track(&mut self, current: u64, generation: u64, track: Arc<UpTrack>, t: f64) -> Adopted {
        if current != generation {
            return Adopted::Stale;
        }
        self.track = Some((generation, track));
        self.follow_track(generation, t);
        if self.level_from_track() { Adopted::Levelled(Box::new(self.projection)) } else { Adopted::Kept }
    }

    /// The file's spherical metadata, read when it loads. When the file already has a track (an
    /// LRV preview carries its original's), a dual fisheye without a fixed level takes the track's.
    fn set_detected(&mut self, detected: Option<Projection>) {
        self.detected = detected;
        self.level_from_track();
    }

    /// Gives the detected dual fisheye the level from the track when it has no fixed level (its
    /// first seconds were not still), in the projection in effect too: the picture can then be
    /// levelled, and the listener must hear of it. True when it did.
    fn level_from_track(&mut self) -> bool {
        let Some(level) = self.dynamic else { return false };
        let unlevelled = |p: &Projection| p.kind == ProjectionKind::DualFisheye && p.lenses.is_some_and(|l| l.level.is_none());
        if !self.detected.as_ref().is_some_and(unlevelled) {
            return false;
        }
        let shows_detected = self.override_.is_none();
        for p in [self.detected.as_mut(), shows_detected.then_some(&mut self.projection)].into_iter().flatten() {
            if let Some(l) = p.lenses.as_mut() {
                l.level = Some(level);
            }
        }
        true
    }
}

/// What became of a track that arrived ([`V360::adopt_track`]).
#[derive(Debug, PartialEq)]
enum Adopted {
    /// Built for a file that no longer plays: nothing changed.
    Stale,
    /// Kept and followed.
    Kept,
    /// Kept, and the file, which had no fixed level, now has one: the projection to report.
    Levelled(Box<Projection>),
}

/// The angle of the turn from rotation `a` to rotation `b`, degrees.
fn turn_degrees(a: &Rotation, b: &Rotation) -> f64 {
    // trace(a^T b) = 1 + 2 cos(angle)
    let trace: f64 = (0..3).map(|i| (0..3).map(|k| a[k][i] * b[k][i]).sum::<f64>()).sum();
    ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees()
}

struct Shared {
    // Declared before `mpv`: fields drop in order and libmpv requires the render context to be
    // freed before its mpv handle is destroyed.
    render: Mutex<Option<GlRenderContext>>,
    /// The host of the attached renderer, asked to draw again when the picture it projects
    /// changes without a new frame (the continuous level while paused). `None` once detached.
    render_host: Mutex<Option<Arc<dyn RenderHost>>>,
    render_api: bool,
    mpv: Mpv,
    listener: Arc<dyn PlayerListener>,
    settings: Mutex<Settings>,
    rules: ResumeRules,
    state: Mutex<PlaybackState>,
    file: Mutex<FileCtx>,
    resume: Mutex<ResumeStore>,
    dialogue_filter: Mutex<Option<&'static str>>,
    sub_style: SubStyle,
    wake: Mutex<bool>,
    wake_cv: Condvar,
    stop: AtomicBool,
    v360: Mutex<V360>,
    /// Serialises changes of the 360 mode in mpv (hook thread and `set_projection`).
    v360_apply: Mutex<()>,
    /// Path of the installed shader, in the form mpv takes.
    shader_path: String,
    /// The view changed: the view thread must push it to mpv.
    view_dirty: Mutex<bool>,
    view_cv: Condvar,
    /// A projection change to report to the listener from the event thread, with the generation of
    /// the file it is about: dropped when another file was loaded before it was reported.
    projection_notice: Mutex<Option<(u64, Projection)>>,
    /// The thread building the continuous level of the current file, if any (one at a time).
    level_loader: Mutex<Option<LevelLoader>>,
}

/// A thread building a continuous level ([`Shared::start_level_track`]).
struct LevelLoader {
    /// Set when its file is no longer the one playing: it stops at its next check.
    cancel: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// The player. Create with [`Player::new`]; always call [`Player::shutdown`] (also done on drop).
pub struct Player {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
    view_thread: Mutex<Option<JoinHandle<()>>>,
    thread_id: ThreadId,
}

impl Player {
    pub fn new(config: PlayerConfig, listener: Arc<dyn PlayerListener>) -> Result<Arc<Player>> {
        let lib = MpvLib::load(&config.libmpv_path)?;
        std::fs::create_dir_all(&config.data_dir)?;
        // mpv does not create the shader cache directory itself; without it
        // nothing is cached and warm starts lose ~190 ms.
        let shader_cache = config.data_dir.join("shader-cache");
        std::fs::create_dir_all(&shader_cache)?;
        let shader_path = view360::install_shader(&config.data_dir)?;
        let opt = |k: &str, v: &str| (k.to_string(), v.to_string());
        let mut options = vec![
            opt("vo", "gpu-next"),
            opt("audio-display", "no"),
            opt("deinterlace", "auto"),
            opt("hwdec", hwdec_value(config.settings.hardware_decoding)),
            opt("osc", "no"),
            opt("osd-level", "0"),
            opt("input-default-bindings", "no"),
            opt("input-vo-keyboard", "no"),
            opt("keep-open", "yes"),
            opt("idle", "yes"),
            opt("sub-auto", "fuzzy"),
            opt("sub-file-paths", "subs:Subs:sub:Subtitles"),
            opt("sub-scale", &config.settings.subtitle_scale.scale().to_string()),
            opt("audio-device", config.settings.audio_device.as_deref().unwrap_or("auto")),
            opt("gpu-shader-cache-dir", &shader_cache.to_string_lossy()),
            opt("volume", &config.settings.volume.to_string()),
            opt("terminal", "no"),
        ];
        match config.wid {
            _ if config.render_api => {
                options.push(opt("vo", "libmpv"));
                // Direct rendering needs `glFenceSync`, which the render API hides from libmpv
                // (see `no_fence_sync` in `mpv.rs`). It only ever turns on by itself with
                // OpenGL 4.4 on AMD or NVIDIA when decoding in software.
                options.push(opt("vd-lavc-dr", "no"));
            }
            Some(wid) => options.push(opt("wid", &wid.to_string())),
            None => {
                options.push(opt("vo", "null"));
                options.push(opt("ao", "null"));
            }
        }
        options.extend(config.mpv_options.iter().cloned());

        let mpv = Mpv::new(lib, &options)?;
        // mpv's own subtitle border style, restored when the dark background is turned off again.
        let sub_style = SubStyle {
            border: mpv.get_property_string("sub-border-style").unwrap_or_else(|_| "outline-and-shadow".into()),
            back: mpv.get_property_string("sub-back-color").ok(),
        };
        if config.settings.subtitle_background {
            sub_style.apply(&mpv, true)?;
        }
        let dialogue_filter = dialogue_filter(config.settings.clearer_dialogue, None, None);
        if let Some(filter) = dialogue_filter {
            mpv.command(&["af", "add", filter])?;
        }
        let observed = [
            ("time-pos", MpvFormat::Double),
            ("duration", MpvFormat::Double),
            ("pause", MpvFormat::Flag),
            ("volume", MpvFormat::Double),
            ("mute", MpvFormat::Flag),
            ("speed", MpvFormat::Double),
            ("aid", MpvFormat::String),
            ("sid", MpvFormat::String),
            ("eof-reached", MpvFormat::Flag),
            ("paused-for-cache", MpvFormat::Flag),
            ("path", MpvFormat::String),
            ("demuxer-cache-time", MpvFormat::Double),
            ("track-list", MpvFormat::Node),
            (AUDIO_SOURCE_CHANNELS, MpvFormat::Int64),
            // A new device can negotiate the same channel count as the previous device.
            (AUDIO_OUTPUT_CHANNELS, MpvFormat::None),
        ];
        for (i, (name, fmt)) in observed.iter().enumerate() {
            mpv.observe(name, *fmt, i as u64 + 1)?;
        }
        // Track choice runs inside this hook, before decoders are created.
        mpv.hook_add(HOOK_PRELOADED, HOOK_ID)?;
        if let Err(e) = mpv.request_log_messages("warn") {
            log::debug!("cannot request mpv log messages: {e}");
        }

        let state = PlaybackState {
            volume: f64::from(config.settings.volume),
            speed: 1.0,
            ..PlaybackState::default()
        };
        let level = config.settings.level_horizon;
        let shared = Arc::new(Shared {
            render: Mutex::new(None),
            render_host: Mutex::new(None),
            render_api: config.render_api,
            mpv,
            listener,
            settings: Mutex::new(config.settings),
            rules: config.resume_rules,
            state: Mutex::new(state),
            file: Mutex::new(FileCtx::default()),
            resume: Mutex::new(ResumeStore::load(&config.data_dir)),
            dialogue_filter: Mutex::new(dialogue_filter),
            sub_style,
            wake: Mutex::new(false),
            wake_cv: Condvar::new(),
            stop: AtomicBool::new(false),
            v360: Mutex::new(V360 {
                override_: None,
                detected: None,
                projection: Projection::flat(),
                view: ViewState::default(),
                active: false,
                saved: Vec::new(),
                level,
                track: None,
                dynamic: None,
            }),
            v360_apply: Mutex::new(()),
            shader_path,
            view_dirty: Mutex::new(false),
            view_cv: Condvar::new(),
            projection_notice: Mutex::new(None),
            level_loader: Mutex::new(None),
        });

        let weak = Arc::downgrade(&shared);
        shared.mpv.set_wakeup_callback(Box::new(move || {
            if let Some(s) = weak.upgrade() {
                *lock(&s.wake) = true;
                s.wake_cv.notify_one();
            }
        }));

        let worker = Arc::clone(&shared);
        let handle = std::thread::Builder::new()
            .name("lanterna-events".into())
            .spawn(move || worker.run())
            .map_err(|e| CoreError::Io(e.to_string()))?;
        let thread_id = handle.thread().id();
        let view_worker = Arc::clone(&shared);
        let view_handle = std::thread::Builder::new()
            .name("lanterna-view".into())
            .spawn(move || view_worker.run_view())
            .map_err(|e| CoreError::Io(e.to_string()))?;
        Ok(Arc::new(Player {
            shared,
            thread: Mutex::new(Some(handle)),
            view_thread: Mutex::new(Some(view_handle)),
            thread_id,
        }))
    }

    fn alive(&self) -> Result<&Shared> {
        if self.shared.stop.load(Ordering::SeqCst) {
            Err(CoreError::Shutdown)
        } else {
            Ok(&self.shared)
        }
    }

    /// Latest state snapshot.
    pub fn state(&self) -> PlaybackState {
        lock(&self.shared.state).clone()
    }

    /// Loads a file (replacing the current one) and builds its folder playlist.
    pub fn open(&self, path: &Path) -> Result<()> {
        let s = self.alive()?;
        if !path.is_file() {
            return Err(CoreError::Io(format!("not a file: {}", path.display())));
        }
        let playlist = FolderPlaylist::for_file(path);
        s.load(path, Some(playlist))
    }

    /// Replaces the playlist with the supported files in the selection and opens the first one.
    pub fn open_files(&self, paths: impl IntoIterator<Item = impl AsRef<Path>>) -> Result<()> {
        let s = self.alive()?;
        let playlist = FolderPlaylist::from_files(paths);
        let path = playlist
            .current()
            .ok_or_else(|| CoreError::InvalidArgument("no supported media files".into()))?
            .to_path_buf();
        if !path.is_file() {
            return Err(CoreError::Io(format!("not a file: {}", path.display())));
        }
        s.load(&path, Some(playlist))
    }

    /// Replaces the playlist with an ordered selection without reloading: the file that is playing
    /// stays current. Used to grow a selection while its first file is already playing.
    pub fn set_selection(&self, paths: &[PathBuf]) -> Result<()> {
        let s = self.alive()?;
        let mut f = lock(&s.file);
        let current = f.playlist.as_ref().and_then(|p| p.current()).map(Path::to_path_buf);
        let present: Vec<&PathBuf> = paths.iter().filter(|p| p.is_file()).collect();
        let mut playlist = FolderPlaylist::from_selection(present, current.as_deref());
        playlist.set_repeat(f.repeat);
        playlist.set_shuffle(f.shuffle);
        f.playlist = Some(playlist);
        Ok(())
    }

    /// Sets playlist repeat for the current and future playlists. The shell handles
    /// [`Repeat::File`] through mpv's `loop-file`.
    pub fn set_repeat(&self, repeat: Repeat) -> Result<()> {
        let mut f = lock(&self.alive()?.file);
        f.repeat = repeat;
        if let Some(playlist) = &mut f.playlist {
            playlist.set_repeat(repeat);
        }
        Ok(())
    }

    /// Sets shuffle for the current and future playlists.
    pub fn set_shuffle(&self, enabled: bool) -> Result<()> {
        let mut f = lock(&self.alive()?.file);
        f.shuffle = enabled;
        if let Some(playlist) = &mut f.playlist {
            playlist.set_shuffle(enabled);
        }
        Ok(())
    }

    /// Pauses or resumes. Resuming on the last frame of a finished file plays it again from the start.
    pub fn toggle_pause(&self) -> Result<()> {
        let s = self.alive()?;
        if s.mpv.get_property_bool("pause").unwrap_or(false) && self.restart_if_finished()? {
            return Ok(());
        }
        s.mpv.command(&["cycle", "pause"])
    }

    /// Pauses or resumes. Resuming on the last frame of a finished file plays it again from the start.
    pub fn set_paused(&self, paused: bool) -> Result<()> {
        if !paused && self.restart_if_finished()? {
            return Ok(());
        }
        self.alive()?.mpv.set_property_bool("pause", paused)
    }

    /// With `keep-open` the player stays paused on the last frame at the end of a file, and plain
    /// unpausing would do nothing there. Asks mpv directly, not the cached state, so a resume right
    /// after the end is not missed. Returns whether playback restarted.
    fn restart_if_finished(&self) -> Result<bool> {
        let s = self.alive()?;
        if !s.mpv.get_property_bool("eof-reached").unwrap_or(false) {
            return Ok(false);
        }
        s.mpv.command(&["seek", "0", "absolute", "exact"])?;
        s.mpv.set_property_bool("pause", false)?;
        Ok(true)
    }

    pub fn seek_absolute(&self, secs: f64) -> Result<()> {
        self.seek_absolute_with(secs, SeekPrecision::Default)
    }

    /// Seeks to an absolute position with the given precision (keyframe-only while scrubbing,
    /// exact on release).
    pub fn seek_absolute_with(&self, secs: f64, precision: SeekPrecision) -> Result<()> {
        let s = self.alive()?;
        check_finite(secs)?;
        lock(&s.file).seek_flag = true;
        s.mpv.command(&["seek", &format!("{:.3}", secs.max(0.0)), precision.flags()])
    }

    /// Steps one frame forward (pauses playback).
    pub fn frame_step(&self) -> Result<()> {
        let s = self.alive()?;
        lock(&s.file).seek_flag = true;
        s.mpv.command(&["frame-step"])
    }

    /// Steps one frame back (pauses playback).
    pub fn frame_back_step(&self) -> Result<()> {
        let s = self.alive()?;
        lock(&s.file).seek_flag = true;
        s.mpv.command(&["frame-back-step"])
    }

    /// `(index, count)` of the current file in the playlist (`None` before any file).
    pub fn folder_position(&self) -> Option<(usize, usize)> {
        lock(&self.shared.file).playlist.as_ref().map(|p| (p.index(), p.items().len()))
    }

    /// Whether the current playlist is being played in shuffled order.
    pub fn is_shuffled(&self) -> bool {
        lock(&self.shared.file).playlist.as_ref().is_some_and(|p| p.is_shuffled())
    }

    /// A snapshot in playback order, for a shell that is displaying the playlist.
    pub fn playlist(&self) -> Option<FolderPlaylist> {
        lock(&self.shared.file).playlist.clone()
    }

    /// Plays the selected row without replacing its playlist. Stale rows are ignored.
    pub fn play_playlist_item(&self, index: usize, path: &Path) -> Result<bool> {
        let s = self.alive()?;
        let stale = |f: &FileCtx| {
            f.playlist.as_ref().is_none_or(|playlist| {
                playlist.index() == index || playlist.items().get(index).is_none_or(|item| item != path)
            })
        };
        if stale(&lock(&s.file)) {
            return Ok(false);
        }
        if !path.is_file() {
            return Err(CoreError::Io(format!("not a file: {}", path.display())));
        }
        // Reads the files, so it runs without the lock; the checks are repeated once it is taken.
        let plan = s.insta_plan(path);
        {
            let mut f = lock(&s.file);
            if stale(&f) {
                return Ok(false);
            }
            if !path.is_file() {
                return Err(CoreError::Io(format!("not a file: {}", path.display())));
            }
            let played = plan.as_ref().map_or_else(|| path.to_path_buf(), |p| p.main.clone());
            s.load_file(&mut f, path, None, plan, false)?;
            if let Some(playlist) = &mut f.playlist {
                playlist.select(index);
                // The entry names the file that plays (the `_10_` file when its pair cannot be used).
                playlist.set_current_path(&played);
            }
        }
        s.flush_resume();
        Ok(true)
    }

    pub fn seek_relative(&self, secs: f64) -> Result<()> {
        let s = self.alive()?;
        check_finite(secs)?;
        lock(&s.file).seek_flag = true;
        s.mpv.command(&["seek", &format!("{secs:.3}"), "relative+exact"])
    }

    /// Volume in percent, clamped to 0..=130.
    pub fn set_volume(&self, volume: f64) -> Result<()> {
        check_finite(volume)?;
        self.alive()?.mpv.set_property_f64("volume", volume.clamp(0.0, 130.0))
    }

    pub fn set_muted(&self, muted: bool) -> Result<()> {
        self.alive()?.mpv.set_property_bool("mute", muted)
    }

    /// Speed factor, clamped to 0.25..=4.0.
    pub fn set_speed(&self, speed: f64) -> Result<()> {
        check_finite(speed)?;
        self.alive()?.mpv.set_property_f64("speed", speed.clamp(0.25, 4.0))
    }

    /// Forces a display aspect ratio (width / height); `None` restores the file's own.
    pub fn set_aspect_override(&self, ratio: Option<f64>) -> Result<()> {
        let s = self.alive()?;
        match ratio {
            Some(r) if r.is_finite() && r > 0.0 => {
                s.mpv.set_property_string("video-aspect-override", &format!("{r:.6}"))
            }
            Some(_) => Err(CoreError::InvalidArgument("aspect ratio must be positive".into())),
            None => s.mpv.set_property_string("video-aspect-override", "no"),
        }
    }

    /// Does nothing for an Insta360 file with both lenses merged: its filter graph takes the audio
    /// of the first file whatever track is selected.
    pub fn select_audio(&self, id: i64) -> Result<()> {
        let s = self.alive()?;
        if lock(&s.file).insta.merged {
            return Ok(());
        }
        s.change_file_preferences(
            |mpv| mpv.set_property_i64("aid", id),
            |prefs| prefs.audio_track = Some(id),
        )
    }

    /// `None` turns subtitles off.
    pub fn select_subtitle(&self, id: Option<i64>) -> Result<()> {
        let s = self.alive()?;
        s.change_file_preferences(
            |mpv| match id {
                Some(id) => mpv.set_property_i64("sid", id),
                None => mpv.set_property_string("sid", "no"),
            },
            |prefs| prefs.subtitle_track = Some(id.map_or(SubtitleTrackChoice::Off, SubtitleTrackChoice::Track)),
        )
    }

    /// Hides the original subtitles while their translation is on its way, or shows them again.
    pub fn set_subtitle_visibility(&self, visible: bool) -> Result<()> {
        self.alive()?.mpv.set_property_string("sub-visibility", if visible { "yes" } else { "no" })
    }

    /// The current file's remembered preferences, independent of the resume position setting.
    pub fn file_preferences(&self) -> FilePrefs {
        let f = lock(&self.shared.file);
        self.shared.file_preferences(f.key.as_deref().filter(|_| f.loaded))
    }

    /// Sets and remembers the current file's subtitle delay, in seconds.
    pub fn set_subtitle_delay(&self, seconds: f64) -> Result<()> {
        let s = self.alive()?;
        check_finite(seconds)?;
        s.change_file_preferences(
            |mpv| mpv.set_property_f64("file-local-options/sub-delay", seconds),
            |prefs| prefs.sub_delay = Some(seconds),
        )
    }

    /// Sets and remembers the current file's audio delay, in seconds.
    pub fn set_audio_delay(&self, seconds: f64) -> Result<()> {
        let s = self.alive()?;
        check_finite(seconds)?;
        s.change_file_preferences(
            |mpv| mpv.set_property_f64("file-local-options/audio-delay", seconds),
            |prefs| prefs.audio_delay = Some(seconds),
        )
    }

    /// Sets and remembers a clockwise rotation, in degrees, relative to the file's metadata.
    pub fn set_rotation(&self, degrees: u32) -> Result<()> {
        let s = self.alive()?;
        if !matches!(degrees, 0 | 90 | 180 | 270) {
            return Err(CoreError::InvalidArgument("rotation must be 0, 90, 180 or 270 degrees".into()));
        }
        s.change_file_preferences(
            |mpv| apply_rotation(mpv, degrees),
            |prefs| prefs.rotation = Some(degrees),
        )
    }

    /// Source rotation before any user override.
    pub fn source_rotation(&self) -> Result<u32> {
        Ok(source_rotation(&self.alive()?.mpv))
    }

    /// Sets the session crop. Spherical playback always has panscan off.
    pub fn set_fill_screen(&self, enabled: bool) -> Result<()> {
        let s = self.alive()?;
        let _apply = lock(&s.v360_apply);
        let fill = enabled && !lock(&s.v360).projection.is_360();
        s.mpv.set_property_f64("panscan", f64::from(fill))
    }

    /// Applies a loop to the loaded file only; mpv restores the options when leaving it. Returns
    /// false, changing nothing, when `path` is not the file that is loaded.
    pub fn set_ab_loop(&self, path: &str, range: Option<(f64, f64)>) -> Result<bool> {
        let s = self.alive()?;
        let mut file = lock(&s.file);
        if !file.loaded || lock(&s.state).path.as_deref() != Some(path) {
            return Ok(false);
        }
        let a = "file-local-options/ab-loop-a";
        let b = "file-local-options/ab-loop-b";
        if let Some((start, end)) = range {
            check_finite(start)?;
            check_finite(end)?;
            if start < 0.0 || start >= end {
                return Err(CoreError::InvalidArgument("invalid A-B loop range".into()));
            }
            s.mpv.set_property_f64(a, start)?;
            if let Err(e) = s.mpv.set_property_f64(b, end) {
                let _ = s.mpv.set_property_string(a, "no");
                return Err(e);
            }
        } else {
            s.mpv.set_property_string(b, "no")?;
            s.mpv.set_property_string(a, "no")?;
        }
        // The loop the preview holds now, for the original if the preview fails.
        if let Some(p) = file.preview.as_mut() {
            p.holds.ab_loop = range;
        }
        Ok(true)
    }

    /// Keeps subtitles clear of an overlay (the control bar): `inset_px` is the height, in window
    /// pixels, of the strip at the bottom of the window that subtitles must stay above; `None`
    /// (or an inset within mpv's own bottom margin) restores the default placement. Uses `sub-pos`,
    /// the one option that moves text subtitles and ASS lines placed by their style alike (ASS
    /// ignores `sub-margin-y`); ASS lines with an explicit `\pos` stay where the author put them.
    pub fn set_subtitle_bottom_inset(&self, inset_px: Option<u32>, window_height_px: u32) -> Result<()> {
        let pos = subtitle_pos_for_inset(inset_px, window_height_px);
        self.alive()?.mpv.set_property_i64("sub-pos", pos)
    }

    /// Loads an external subtitle file and selects it.
    pub fn add_subtitle_file(&self, path: &Path) -> Result<()> {
        let p = path_str(path)?;
        self.alive()?.mpv.command(&["sub-add", p, "select"])
    }

    pub fn next_chapter(&self) -> Result<()> {
        self.step_chapter(1)
    }

    pub fn previous_chapter(&self) -> Result<()> {
        self.step_chapter(-1)
    }

    fn step_chapter(&self, delta: i64) -> Result<()> {
        let s = self.alive()?;
        let count = s.mpv.get_property_i64("chapters").unwrap_or(0);
        if count == 0 {
            return Ok(());
        }
        let current = s.mpv.get_property_i64("chapter").unwrap_or(0);
        if delta > 0 && current + 1 >= count {
            return Ok(());
        }
        lock(&s.file).seek_flag = true;
        s.mpv.command(&["add", "chapter", &delta.to_string()])
    }

    /// Saves the current video frame (without subtitles) to `path`.
    pub fn screenshot(&self, path: &Path) -> Result<()> {
        let p = path_str(path)?;
        self.alive()?.mpv.command(&["screenshot-to-file", p, "video"])
    }

    /// Plays the next file in the playlist. `Ok(false)` when there is no next file.
    pub fn next_in_folder(&self) -> Result<bool> {
        self.step_folder(true)
    }

    /// Plays the previous file in the playlist. `Ok(false)` when there is no previous file.
    pub fn previous_in_folder(&self) -> Result<bool> {
        self.step_folder(false)
    }

    fn step_folder(&self, forward: bool) -> Result<bool> {
        let s = self.alive()?;
        let target = {
            let mut f = lock(&s.file);
            let Some(pl) = f.playlist.as_mut() else { return Ok(false) };
            let next = if forward { pl.next() } else { pl.previous() };
            next.map(Path::to_path_buf)
        };
        match target {
            Some(p) => {
                s.load(&p, None)?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Applies new settings at runtime. Preferred languages and the subtitle mode apply to the next
    /// file, and also re-run the subtitle choice for the current file when the subtitle mode or
    /// the subtitle languages changed (the current audio track is kept). `remember_position`
    /// applies immediately and `hardware_decoding` switches mpv's `hwdec` live.
    pub fn update_settings(&self, new: Settings) -> Result<()> {
        let s = self.alive()?;
        let old = std::mem::replace(&mut *lock(&s.settings), new.clone());
        let mut result = Ok(());
        let mut apply = |next| {
            if result.is_ok() {
                result = next;
            }
        };
        if old.hardware_decoding != new.hardware_decoding {
            let mut f = lock(&s.file);
            if f.insta.merged {
                // The merged file keeps its copy variant (or software decoding) until it ends.
                f.hwdec_resync = true;
            } else {
                apply(s.mpv.set_property_string("hwdec", hwdec_value(new.hardware_decoding)));
            }
        }
        if old.subtitle_scale != new.subtitle_scale {
            apply(s.mpv.set_property_f64("sub-scale", new.subtitle_scale.scale()));
        }
        if old.subtitle_background != new.subtitle_background {
            apply(s.sub_style.apply(&s.mpv, new.subtitle_background));
        }
        if old.level_horizon != new.level_horizon {
            lock(&s.v360).level = new.level_horizon;
            // The view thread pushes the new parameters (only while the 360 mode is on).
            *lock(&s.view_dirty) = true;
            s.view_cv.notify_one();
        }
        let f = lock(&s.file);
        if old.audio_device != new.audio_device {
            // Let the new device negotiate its output layout with the full source channel count.
            apply(s.update_dialogue_filter(false));
            apply(s.mpv.set_property_string("audio-device", new.audio_device.as_deref().unwrap_or("auto")));
        } else if old.clearer_dialogue != new.clearer_dialogue {
            apply(s.update_dialogue_filter(f.loaded));
        }
        if f.loaded && (old.subtitle_mode != new.subtitle_mode || old.subtitle_languages != new.subtitle_languages) {
            apply(s.rechoose_subtitle(f.key.as_deref()));
        }
        result
    }

    /// Reads an mpv property as text, for diagnostics and tests.
    #[doc(hidden)]
    pub fn mpv_property(&self, name: &str) -> Result<String> {
        self.alive()?.mpv.get_property_string(name)
    }

    /// Sets an mpv property or option at runtime. For output options that depend on the platform
    /// shell's display (the macOS shell switches the colour output for HDR video on an EDR screen);
    /// player behaviour belongs in the typed methods above.
    pub fn set_mpv_property(&self, name: &str, value: &str) -> Result<()> {
        self.alive()?.mpv.set_property_string(name, value)
    }

    /// What the loaded file looks like to the casting table, read from mpv's properties.
    /// Call after the file has loaded.
    pub fn cast_media(&self) -> Result<crate::cast::CastMedia> {
        self.alive()?.cast_media()
    }

    /// Audio output devices mpv currently lists, as `(name, description)`. Read from the player's own
    /// instance, so no second libmpv is needed; an error or an empty list means "unknown".
    pub fn audio_devices(&self) -> Result<Vec<(String, String)>> {
        let node = self.alive()?.mpv.get_property_node("audio-device-list")?;
        Ok(node.as_array().unwrap_or_default().iter().filter_map(|device| {
            Some((device.get("name")?.as_str()?.to_owned(), device.get("description")?.as_str()?.to_owned()))
        }).collect())
    }

    /// Runs an mpv command (for example `screenshot-to-file`), for diagnostics and tests.
    #[doc(hidden)]
    pub fn mpv_command(&self, args: &[&str]) -> Result<()> {
        self.alive()?.mpv.command(args)
    }

    /// The projection in effect for the current file: the manual choice, else the file's spherical
    /// metadata, else flat. Also in [`MediaInfo::projection`] when a file loads.
    pub fn projection(&self) -> Projection {
        lock(&self.shared.v360).projection
    }

    /// The projection as it must be drawn right now: [`Player::projection`] with the level that
    /// follows the camera's motion frame by frame when the file has a continuous level. A host that
    /// projects the picture itself (a `render_api` player) reads this before each frame.
    pub fn shown_projection(&self) -> Projection {
        lock(&self.shared.v360).shown()
    }

    /// Forces 360 on or off for the current file (for videos whose metadata is missing or wrong);
    /// `None` goes back to what the file says. The choice lasts until another file is loaded, the
    /// view restarts from the straight-ahead direction, and the listener's `on_projection_changed`
    /// is called (on the event thread) when the result differs.
    pub fn set_projection(&self, choice: Option<ProjectionOverride>) -> Result<()> {
        let s = self.alive()?;
        let before = lock(&s.v360).projection;
        lock(&s.v360).override_ = choice;
        let now = s.apply_projection(false);
        if now != before {
            let generation = lock(&s.file).generation;
            *lock(&s.projection_notice) = Some((generation, now));
            *lock(&s.wake) = true;
            s.wake_cv.notify_one();
        }
        Ok(())
    }

    /// The current 360 view ([`ViewState::default`] when the video is not 360).
    pub fn view(&self) -> ViewState {
        lock(&self.shared.v360).view
    }

    /// The view, the projection and the rotation that levels the picture before the view turns,
    /// read together, for a host that projects the picture itself (`render_api`). The rotation is
    /// the camera's levelling of a dual-fisheye picture that carries one while
    /// [`Settings::level_horizon`] is on, else `None`: the continuous level at the playback time
    /// last followed when the file has one, else the fixed level, as the shader path applies it.
    /// When the continuous level moves the host is asked to draw again
    /// ([`RenderHost::on_frame_ready`]), also while paused.
    pub fn sphere_view(&self) -> (ViewState, Projection, Option<crate::projection::Rotation>) {
        let v = lock(&self.shared.v360);
        (v.view, v.projection, v.render_level())
    }

    /// Looks at `yaw` (to the right, wrapped to -180..=180) and `pitch` (up, clamped to +-90) with a
    /// horizontal field of view of `fov` degrees (clamped to 30..=120). Cheap and non-blocking: it
    /// only stores the value; a worker thread pushes the latest one to mpv, so calls at 60-120 Hz
    /// coalesce. Does nothing (and returns `Ok`) when the video is not 360.
    pub fn set_view(&self, yaw: f64, pitch: f64, fov: f64) -> Result<()> {
        check_finite(yaw)?;
        check_finite(pitch)?;
        check_finite(fov)?;
        self.alive()?.update_view(|v| ViewState { yaw, pitch, fov, ..v });
        Ok(())
    }

    /// Turns the view by `dyaw` (right +) and `dpitch` (up +) degrees; pitch stops at +-90.
    pub fn rotate_view(&self, dyaw: f64, dpitch: f64) -> Result<()> {
        check_finite(dyaw)?;
        check_finite(dpitch)?;
        self.alive()?.update_view(|v| ViewState { yaw: v.yaw + dyaw, pitch: v.pitch + dpitch, ..v });
        Ok(())
    }

    /// Zooms by `factor` (> 1 zooms in: the field of view is divided by it), within 30..=120 degrees.
    pub fn zoom_view(&self, factor: f64) -> Result<()> {
        check_finite(factor)?;
        if factor <= 0.0 {
            return Err(CoreError::InvalidArgument("zoom factor must be positive".into()));
        }
        self.alive()?.update_view(|v| ViewState { fov: v.fov / factor, ..v });
        Ok(())
    }

    /// Back to the direction in the file's metadata (straight ahead without) and a 90 degree field.
    pub fn reset_view(&self) -> Result<()> {
        let s = self.alive()?;
        let initial = ViewState::initial(&lock(&s.v360).projection);
        s.update_view(|_| initial);
        Ok(())
    }

    /// Creates the OpenGL render context so mpv can draw into the host's framebuffer. Only for
    /// players created with `render_api = true`. Call it on the thread that owns the current OpenGL
    /// context, with that context current, before [`Player::open`]: until a renderer is attached mpv
    /// holds the video output back (audio and metadata still load). Attaching twice is an error.
    pub fn attach_gl_renderer(&self, host: Arc<dyn RenderHost>) -> Result<()> {
        let sh = self.alive()?;
        if !sh.render_api {
            return Err(CoreError::InvalidArgument("the player was not created with render_api".into()));
        }
        let mut slot = lock(&sh.render);
        if slot.is_some() {
            return Err(CoreError::InvalidArgument("a renderer is already attached".into()));
        }
        let proc_host = Arc::clone(&host);
        let update_host = Arc::clone(&host);
        let callbacks = GlRenderCallbacks {
            get_proc_address: Box::new(move |name| proc_host.get_proc_address(name.to_string()) as usize),
            on_update: Box::new(move || update_host.on_frame_ready()),
        };
        *slot = Some(GlRenderContext::new(&sh.mpv, callbacks)?);
        *lock(&sh.render_host) = Some(host);
        Ok(())
    }

    /// Draws the current video frame into framebuffer `fbo` (`width` x `height` pixels), flipped
    /// vertically when `flip_y` is true. Call it on the GL thread, with the GL context current,
    /// after [`RenderHost::on_frame_ready`] and whenever the surface needs repainting (resize, a
    /// fresh buffer from the host). It always draws: with no new frame mpv redraws the last one
    /// (black before any file is loaded). Returns whether mpv reported a new frame since the last
    /// call; swap buffers and call [`Player::report_swap`] only then.
    pub fn render_frame(&self, fbo: i32, width: i32, height: i32, flip_y: bool) -> Result<bool> {
        let sh = self.alive()?;
        let slot = lock(&sh.render);
        let Some(ctx) = slot.as_ref() else {
            return Err(CoreError::InvalidArgument("no renderer attached".into()));
        };
        if width <= 0 || height <= 0 || fbo < 0 {
            return Err(CoreError::InvalidArgument(format!("bad render target {fbo} {width}x{height}")));
        }
        // libmpv requires update() before render(); its flags tell whether the frame is new.
        let new_frame = ctx.update();
        ctx.render(fbo, width, height, flip_y)?;
        Ok(new_frame)
    }

    /// Tells mpv the frame drawn by [`Player::render_frame`] was presented. Does nothing without a
    /// renderer.
    pub fn report_swap(&self) {
        if let Some(ctx) = lock(&self.shared.render).as_ref() {
            ctx.report_swap();
        }
    }

    /// Frees the render context. Call it on the GL thread with the GL context current, before
    /// [`Player::shutdown`]. When it returns, `RenderHost` is never called again. Does nothing
    /// without a renderer; a new one can be attached afterwards. Must not be called from inside a
    /// `RenderHost` callback.
    pub fn detach_renderer(&self) {
        // The host goes with the context, under the context's lock (the order attaching takes
        // them in), so no attach in progress leaves a host behind; a repaint request in progress
        // ends before this returns.
        let ctx = {
            let mut slot = lock(&self.shared.render);
            lock(&self.shared.render_host).take();
            slot.take()
        };
        if let Some(ctx) = ctx {
            ctx.free();
        }
    }

    /// Test hook: behaves as if the speed check had just found this PC too slow for the loaded
    /// Insta360 file (LRV preview when there is one, else the slow-playback notice). Does nothing
    /// for other files.
    #[doc(hidden)]
    pub fn simulate_slow_playback(&self) {
        self.simulate_slow_playback_of(self.file_generation());
    }

    /// Test hook: the same for a verdict about the file loaded as `generation`, which may have been
    /// replaced since (the verdict is then dropped).
    #[doc(hidden)]
    pub fn simulate_slow_playback_of(&self, generation: u64) {
        if let Ok(s) = self.alive() {
            s.on_too_slow(generation);
        }
    }

    /// Test hook: the continuous level of the file that plays is built from `track`, as if the
    /// camera's motion data had just been read.
    #[doc(hidden)]
    pub fn simulate_level_track(&self, track: crate::horizon::UpTrack) {
        if let Ok(s) = self.alive() {
            let generation = lock(&s.file).generation;
            s.store_track(generation, Arc::new(track));
        }
    }

    /// Test hook: counts the files loaded so far (a verdict names the file it is about by it).
    #[doc(hidden)]
    pub fn file_generation(&self) -> u64 {
        self.alive().map_or(0, |s| lock(&s.file).generation)
    }

    /// Test hook: the speed check of a merged Insta360 file is sampling playback right now.
    #[doc(hidden)]
    pub fn speed_watch_running(&self) -> bool {
        self.alive().is_ok_and(|s| {
            let f = lock(&s.file);
            f.loaded && f.watch.as_ref().is_some_and(|w| w.started && !w.ended)
        })
    }

    /// Writes the current position of the loaded file to the resume store now, with the same
    /// rules as the periodic save and the one in [`Player::shutdown`], and keeps playing. For a host
    /// that may be killed soon after (a session about to end) but is not stopping yet.
    pub fn save_resume_now(&self) {
        if !self.shared.stop.load(Ordering::SeqCst) {
            self.shared.save_resume();
        }
    }

    /// Saves the position and stops the event thread. Safe to call more than once. A renderer the
    /// host forgot to detach is freed here (without a current GL context, so call
    /// [`Player::detach_renderer`] first); no host callback runs after this returns.
    pub fn shutdown(&self) {
        self.shared.stop_and_save();
        *lock(&self.shared.wake) = true;
        self.shared.wake_cv.notify_all();
        *lock(&self.shared.view_dirty) = true;
        self.shared.view_cv.notify_all();
        if std::thread::current().id() != self.thread_id
            && let Some(h) = lock(&self.thread).take()
        {
            let _ = h.join();
        }
        if let Some(h) = lock(&self.view_thread).take()
            && h.thread().id() != std::thread::current().id()
        {
            let _ = h.join();
        }
        self.detach_renderer();
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn check_finite(v: f64) -> Result<()> {
    if v.is_finite() { Ok(()) } else { Err(CoreError::InvalidArgument(format!("not a finite number: {v}"))) }
}

fn path_str(p: &Path) -> Result<&str> {
    p.to_str().ok_or_else(|| CoreError::InvalidArgument(format!("path is not valid UTF-8: {}", p.display())))
}

/// The subtitle border style mpv starts with, so turning the dark background off restores it exactly.
struct SubStyle {
    border: String,
    back: Option<String>,
}

impl SubStyle {
    /// Dark box behind plain text subtitles when `background`, mpv's own style otherwise. ASS subtitles keep their
    /// own style: the ASS override stays at mpv's default ("scale").
    fn apply(&self, mpv: &Mpv, background: bool) -> Result<()> {
        if background {
            mpv.set_property_string("sub-border-style", "background-box")?;
            mpv.set_property_string("sub-back-color", SUBTITLE_BACKGROUND)
        } else {
            mpv.set_property_string("sub-border-style", &self.border)?;
            match &self.back {
                Some(back) => mpv.set_property_string("sub-back-color", back),
                None => Ok(()),
            }
        }
    }
}

/// Semi-opaque black behind text subtitles (mpv colours are #AARRGGBB).
const SUBTITLE_BACKGROUND: &str = "#B0000000";

fn dialogue_filter(enabled: bool, source_channels: Option<i64>, output_channels: Option<i64>) -> Option<&'static str> {
    if !enabled {
        None
    } else if source_channels.is_some_and(|n| n > 2) && output_channels == Some(2) {
        Some(DIALOGUE_STEREO_DOWNMIX)
    } else {
        Some(DIALOGUE_COMPRESSOR)
    }
}

fn apply_rotation(mpv: &Mpv, degrees: u32) -> Result<()> {
    // Numeric video-rotate is already additive in mpv. Zero uses the file's metadata as is.
    mpv.set_property_string("file-local-options/video-rotate", &degrees.to_string())
}

/// Effective clockwise rotation: the file's own metadata plus the user's override.
pub(crate) fn combined_rotation(source: u32, user: u32) -> u32 {
    (source + user) % 360
}

fn source_rotation(mpv: &Mpv) -> u32 {
    mpv.get_property_i64("video-dec-params/rotate").unwrap_or(0).rem_euclid(360) as u32
}

impl Shared {
    /// What the loaded file looks like to the casting table. While the LRV preview plays it is what
    /// was read from the original, whose path and identity the cast serves.
    fn cast_media(&self) -> Result<crate::cast::CastMedia> {
        let (cached, loaded) = {
            let f = lock(&self.file);
            (f.preview.as_ref().map(|p| p.cast.clone()), f.loaded)
        };
        match cached {
            Some(Some(mut media)) => {
                // The host picks subtitles by the preview's track ids: the ones it can pick are those
                // added to the recording (the original's own have no twin in the preview), as the
                // preview lists them now, with their ids and files.
                if loaded && let Ok(tracks) = self.mpv.get_property_node("track-list") {
                    let now = crate::cast::CastMedia::from_mpv("", None, &tracks, None, None);
                    media.subtitles = now.subtitles.into_iter().filter(|s| s.external).collect();
                }
                return Ok(media);
            }
            Some(None) => return Err(CoreError::Unsupported("the original of the preview was not described".into())),
            None => {}
        }
        self.read_cast_media()
    }

    /// The casting description of the file mpv has loaded, from mpv's properties.
    fn read_cast_media(&self) -> Result<crate::cast::CastMedia> {
        let mpv = &self.mpv;
        let format = mpv.get_property_string("file-format")?;
        let duration = mpv.get_property_f64("duration").ok();
        let tracks = mpv.get_property_node("track-list")?;
        let params = mpv.get_property_node("video-params").unwrap_or(MpvNode::None);
        let param = |k: &str| params.get(k).and_then(MpvNode::as_str).map(str::to_string);
        // With hardware decoding `pixelformat` is the surface type (`d3d11`); the real format is `hw-pixelformat`.
        let pixel_format = param("hw-pixelformat").or_else(|| param("pixelformat"));
        Ok(crate::cast::CastMedia::from_mpv(&format, duration, &tracks, pixel_format.as_deref(), param("gamma").as_deref()))
    }

    fn load(&self, path: &Path, playlist: Option<FolderPlaylist>) -> Result<()> {
        let plan = self.insta_plan(path);
        let result = self.load_file(&mut lock(&self.file), path, playlist, plan, false);
        self.flush_resume();
        result
    }

    /// How to open `path` if it is an Insta360 file. Reads the files, so it runs before `file` is locked.
    fn insta_plan(&self, path: &Path) -> Option<insta360_open::OpenPlan> {
        let hardware = lock(&self.settings).hardware_decoding;
        insta360_open::plan(path, hardware)
    }

    /// `same_recording`: the file stands in for the one that plays (the LRV preview, or the original
    /// loaded again after it), so the manual projection choice stays.
    fn load_file(
        &self,
        f: &mut FileCtx,
        path: &Path,
        playlist: Option<FolderPlaylist>,
        plan: Option<insta360_open::OpenPlan>,
        same_recording: bool,
    ) -> Result<()> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(CoreError::Shutdown);
        }
        // Insta360 files load as one picture with both lenses; any other file loads with no options.
        let target = plan.as_ref().map_or(path, |p| p.main.as_path());
        let target_str = path_str(target)?;
        self.record_resume(f);
        let previous = f.insta;
        let new = InstaFile::from_plan(plan.as_ref());
        f.insta = new;
        let loaded = match plan.as_ref().filter(|p| !p.options.is_empty()) {
            Some(plan) => self.mpv.command(&["loadfile", target_str, "replace", "-1", &plan.options]),
            None => self.mpv.command(&["loadfile", target_str, "replace"]),
        };
        if let Err(e) = loaded {
            // The plan does not apply to a file that did not load; the one still playing keeps its state.
            f.insta = InstaFile::after_load(previous, new, false);
            return Err(e);
        }
        // Only a file that did load supersedes the playing one's level track; a failed load keeps it.
        self.cancel_level_track();
        f.generation += 1;
        f.merged_main = plan.as_ref().filter(|p| p.merged).map(|p| p.main.clone());
        f.merged_plan = plan.as_ref().filter(|p| p.merged).cloned();
        f.watch = f.merged_main.is_some().then(|| SpeedWatch::new(f.generation));
        f.preview = None;
        f.preview_failed = false;
        f.position_carried = false;
        f.slow_notice_pending = false;
        f.returned = None;
        f.loaded = false;
        f.key = None;
        f.guard = None;
        f.pending = None;
        f.chosen = None;
        f.detect = spawn_detection(target);
        f.level_source = plan.as_ref().map(|_| target.to_path_buf());
        f.level_request = None;
        f.seek_flag = false;
        f.eof_notified = false;
        if let Some(mut playlist) = playlist {
            // The entry stands for the file that plays (the `_10_` file when its pair cannot be used).
            playlist.set_current_path(target);
            playlist.set_repeat(f.repeat);
            playlist.set_shuffle(f.shuffle);
            f.playlist = Some(playlist);
        }
        // A manual projection choice applies to one recording only.
        let mut v = lock(&self.v360);
        if !same_recording {
            v.override_ = None;
        }
        v.detected = None;
        v.track = None;
        v.dynamic = None;
        Ok(())
    }

    /// Brings mpv in line with the effective projection (override, else metadata, else flat) and
    /// returns it. `keep_view`: the view stays where it is now (read under the same lock, so a turn
    /// made just before is not lost), else it restarts from the projection's initial direction.
    fn apply_projection(&self, keep_view: bool) -> Projection {
        let _serial = lock(&self.v360_apply);
        let (projection, opts, was_active) = {
            let mut v = lock(&self.v360);
            let projection = v.effective();
            v.view = if keep_view { v.view.clamped() } else { ViewState::initial(&projection) };
            v.projection = projection;
            (projection, v.opts(), v.active)
        };
        if self.render_api {
            // The libmpv OpenGL render API uses mpv's old renderer, which rejects the shader's
            // `//!TYPE DYNAMIC float` parameters: the host projects the picture itself from
            // `Player::view`. The state is kept here (`active` lets the view setters work) and the
            // options a sphere needs (no forced aspect, zoom or pan) are applied and restored like
            // in the shader path.
            match (projection.is_360(), was_active) {
                (true, false) => {
                    let saved = self.force_360_options();
                    let mut v = lock(&self.v360);
                    v.active = true;
                    v.saved = saved;
                }
                (false, true) => {
                    let saved = {
                        let mut v = lock(&self.v360);
                        v.active = false;
                        std::mem::take(&mut v.saved)
                    };
                    restore_options(&self.mpv, &saved);
                }
                _ => {}
            }
            return projection;
        }
        match (projection.is_360(), was_active) {
            (true, false) => self.activate_360(&opts),
            (true, true) => {
                if let Err(e) = self.mpv.set_property_string("glsl-shader-opts", &opts) {
                    log::warn!("cannot set the 360 view: {e}");
                }
            }
            (false, true) => self.deactivate_360(),
            (false, false) => {}
        }
        if projection.is_unsupported() {
            log::info!("{:?} projection is not supported; playing the picture as it is", projection.kind);
        }
        projection
    }

    /// Sets the mpv options a sphere needs and returns the values to restore afterwards.
    fn force_360_options(&self) -> Vec<(&'static str, String)> {
        let saved: Vec<(&'static str, String)> = FORCED_OPTIONS
            .iter()
            // Leaving 360 keeps "Fill screen" off until the next toggle.
            .filter(|(name, _)| *name != "panscan")
            .filter_map(|(name, _)| self.mpv.get_property_string(name).ok().map(|v| (*name, v)))
            .collect();
        for (name, value) in FORCED_OPTIONS {
            if let Err(e) = self.mpv.set_property_string(name, value) {
                log::warn!("cannot set {name}={value} for 360 video: {e}");
            }
        }
        saved
    }

    fn activate_360(&self, opts: &str) {
        let saved = self.force_360_options();
        // Parameters first, so the very first frame already has the right view.
        let result = self
            .mpv
            .set_property_string("glsl-shader-opts", opts)
            .and_then(|()| self.mpv.command(&["change-list", "glsl-shaders", "append", &self.shader_path]));
        match result {
            Ok(()) => {
                let mut v = lock(&self.v360);
                v.active = true;
                v.saved = saved;
            }
            Err(e) => {
                log::error!("cannot enable the 360 shader: {e}");
                restore_options(&self.mpv, &saved);
            }
        }
    }

    fn deactivate_360(&self) {
        if let Err(e) = self.mpv.command(&["change-list", "glsl-shaders", "remove", &self.shader_path]) {
            log::warn!("cannot remove the 360 shader: {e}");
        }
        let saved = {
            let mut v = lock(&self.v360);
            v.active = false;
            std::mem::take(&mut v.saved)
        };
        restore_options(&self.mpv, &saved);
    }

    /// Applies `f` to the view of a 360 video (clamped) and wakes the view thread. No-op otherwise.
    fn update_view(&self, f: impl FnOnce(ViewState) -> ViewState) {
        {
            let mut v = lock(&self.v360);
            if !v.active {
                return;
            }
            let new = f(v.view).clamped();
            if new == v.view {
                return;
            }
            v.view = new;
        }
        *lock(&self.view_dirty) = true;
        self.view_cv.notify_one();
    }

    /// The view thread: pushes the latest view to mpv. mpv calls may wait for the video output, which
    /// is why they are not made by the callers; updates that arrive meanwhile coalesce into one.
    fn run_view(self: Arc<Self>) {
        while !self.stop.load(Ordering::SeqCst) {
            {
                let mut d = lock(&self.view_dirty);
                while !*d && !self.stop.load(Ordering::SeqCst) {
                    d = self.view_cv.wait_timeout(d, Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner()).0;
                }
                *d = false;
            }
            if self.stop.load(Ordering::SeqCst) {
                break;
            }
            if self.render_api {
                continue; // the host projects; nothing to push to mpv
            }
            let _serial = lock(&self.v360_apply);
            let opts = {
                let v = lock(&self.v360);
                v.active.then(|| v.opts())
            };
            if let Some(opts) = opts
                && let Err(e) = self.mpv.set_property_string("glsl-shader-opts", &opts)
            {
                log::warn!("cannot update the 360 view: {e}");
            }
        }
    }

    fn resume_rules(&self, kind: MediaKind) -> ResumeRules {
        match kind {
            MediaKind::Audio => ResumeRules { min_duration: AUDIO_MIN_RESUME_DURATION, ..self.rules },
            MediaKind::Video => self.rules,
        }
    }

    /// Sets the per-file start position before playback can produce its first frame.
    fn apply_resume(&self, key: Option<&str>, info: &MediaInfo) -> Option<f64> {
        let rules = self.resume_rules(info.kind);
        if !lock(&self.settings).remember_position || info.duration < rules.min_duration {
            return None;
        }
        let start = lock(&self.resume).resume_position(key?, &rules)?;
        if let Err(e) = self.mpv.set_property_string("file-local-options/start", &format!("{start:.3}")) {
            log::warn!("cannot set the resume position: {e}");
            return None;
        }
        Some(start)
    }

    fn track_prefs(&self) -> TrackPrefs {
        let s = lock(&self.settings);
        TrackPrefs {
            audio_languages: s.audio_languages.clone(),
            subtitle_languages: s.subtitle_languages.clone(),
            subtitle_mode: s.subtitle_mode,
        }
    }

    fn file_preferences(&self, key: Option<&str>) -> FilePrefs {
        key.map_or_else(FilePrefs::default, |key| lock(&self.resume).preferences_for_key(key))
    }

    fn change_file_preferences(
        &self, apply: impl FnOnce(&Mpv) -> Result<()>, update: impl FnOnce(&mut FilePrefs),
    ) -> Result<()> {
        let f = lock(&self.file);
        if self.stop.load(Ordering::SeqCst) {
            return Err(CoreError::Shutdown);
        }
        if !f.loaded {
            return Ok(());
        }
        // The load command takes the same lock, so it cannot replace the file between these steps.
        apply(&self.mpv)?;
        if let Some(key) = f.key.as_deref() {
            let mut store = lock(&self.resume);
            let mut prefs = store.preferences_for_key(key);
            update(&mut prefs);
            store.set_preferences_for_key(key, prefs);
        }
        Ok(())
    }

    fn apply_file_preferences(&self, prefs: FilePrefs) {
        for (name, delay) in [
            ("file-local-options/sub-delay", prefs.sub_delay),
            ("file-local-options/audio-delay", prefs.audio_delay),
        ] {
            if let Some(delay) = delay
                && let Err(e) = self.mpv.set_property_f64(name, delay)
            {
                log::warn!("cannot restore {name}: {e}");
            }
        }
        if let Some(degrees) = prefs.rotation
            && let Err(e) = apply_rotation(&self.mpv, degrees)
        {
            log::warn!("cannot restore video rotation: {e}");
        }
    }

    fn update_dialogue_filter(&self, allow_downmix: bool) -> Result<()> {
        let mut active = lock(&self.dialogue_filter);
        let enabled = lock(&self.settings).clearer_dialogue;
        let (source, output) = if enabled && allow_downmix {
            (
                self.mpv.get_property_i64(AUDIO_SOURCE_CHANNELS).ok(),
                self.mpv.get_property_i64(AUDIO_OUTPUT_CHANNELS).ok(),
            )
        } else {
            (None, None)
        };
        // Audio parameters can briefly disappear while the output is being reconfigured.
        if enabled && allow_downmix && *active == Some(DIALOGUE_STEREO_DOWNMIX)
            && (source.is_none() || (source.is_some_and(|n| n > 2) && output.is_none()))
        {
            return Ok(());
        }
        let next = dialogue_filter(enabled, source, output);
        if *active != next {
            match next {
                // mpv replaces a filter with the same label in place.
                Some(filter) => self.mpv.command(&["af", "add", filter])?,
                None => self.mpv.command(&["af", "remove", DIALOGUE_FILTER_LABEL])?,
            }
            *active = next;
        }
        Ok(())
    }

    fn refresh_dialogue_filter(&self) {
        let f = lock(&self.file);
        if f.loaded && let Err(e) = self.update_dialogue_filter(true) {
            log::warn!("cannot update the dialogue audio filter: {e}");
        }
    }

    /// Chooses and applies the audio and subtitle track. Runs inside the `on_preloaded` hook, so
    /// mpv has not created any decoder yet and the choice costs nothing.
    fn apply_choice(&self, tracks: &[Track], prefs: FilePrefs) -> TrackChoice {
        let choice = choose_tracks_with_file_prefs(tracks, &self.track_prefs(), prefs);
        if let Some(a) = choice.audio
            && let Err(e) = self.mpv.set_property_i64("aid", a)
        {
            log::warn!("cannot select audio track {a}: {e}");
        }
        self.apply_subtitle(choice.subtitle);
        choice
    }

    fn apply_subtitle(&self, id: Option<i64>) {
        let result = match id {
            Some(s) => self.mpv.set_property_i64("sid", s),
            None => self.mpv.set_property_string("sid", "no"),
        };
        if let Err(e) = result {
            log::warn!("cannot select subtitle track: {e}");
        }
    }

    /// Re-runs the subtitle choice for the loaded file. The audio track in use stays: the choice
    /// is made as if it were the only audio track.
    fn rechoose_subtitle(&self, key: Option<&str>) -> Result<()> {
        let mut tracks = parse_tracks(&self.mpv.get_property_node("track-list")?);
        let current_audio = self.mpv.get_property_string("aid").ok().and_then(|v| v.parse::<i64>().ok());
        tracks.retain(|t| t.kind != TrackKind::Audio || Some(t.id) == current_audio);
        let prefs = self.file_preferences(key);
        let choice = choose_tracks_with_file_prefs(&tracks, &self.track_prefs(), prefs);
        self.apply_subtitle(choice.subtitle);
        Ok(())
    }

    /// `on_preloaded` hook: pick the tracks and collect what the listener will be told.
    fn on_preloaded(&self) {
        let (generation, detect) = {
            let mut f = lock(&self.file);
            // A replace can remove the playing entry before its queued hook arrives.
            if self.mpv.get_property_i64("playlist-playing-pos").is_ok_and(|pos| pos < 0) {
                return;
            }
            (f.generation, f.detect.take())
        };
        let detected = detect.and_then(|rx| rx.recv_timeout(DETECT_TIMEOUT).ok()).flatten();
        let mut f = lock(&self.file);
        if f.generation != generation {
            return;
        }
        let list = self.mpv.get_property_node("track-list").unwrap_or(MpvNode::None);
        let insta = f.insta;
        if f.hwdec_resync && !insta.merged {
            f.hwdec_resync = false;
            let value = hwdec_value(lock(&self.settings).hardware_decoding);
            if let Err(e) = self.mpv.set_property_string("hwdec", value) {
                log::warn!("cannot set hwdec={value}: {e}");
            }
        }
        let tracks = visible_tracks(parse_tracks(&list), insta);
        let preview = f.preview.as_ref().map(|p| (p.identity.clone(), p.size));
        // A preview, or the original loaded again after its preview failed, keeps the view.
        let keeps_view = preview.is_some() || f.returned.is_some();
        let preview_missing_twin = f.preview.as_ref().is_some_and(|p| p.missing_twin);
        let preview_missing_lens = f.preview.as_ref().is_some_and(|p| p.missing_lens);
        let path = match &preview {
            Some((identity, ..)) => identity.clone(),
            None => self.mpv.get_property_string("path").unwrap_or_default(),
        };
        let key = file_key(Path::new(&path)).ok();
        let prefs = self.file_preferences(key.as_deref());
        if let Err(e) = self.mpv.set_property_string("sub-visibility", "yes") {
            log::warn!("cannot restore subtitle visibility: {e}");
        }
        self.apply_file_preferences(prefs);
        let choice = self.apply_choice(&tracks, prefs);
        // Allow the audio output to negotiate its layout before selecting a downmix.
        if let Err(e) = self.update_dialogue_filter(false) {
            log::warn!("cannot prepare the dialogue audio filter: {e}");
        }
        // The preview (or the original loaded again after its preview failed) looks the way the
        // file before it does now, from its first frame: the view and the projection choice are the
        // live ones, with any turn or choice made while it loaded.
        {
            let mut v = lock(&self.v360);
            // The preview is filmed by the same camera and seen in the same frame (the view carries
            // over): without motion data of its own it keeps the original's levelling, so the
            // horizon does not jump and the menu item stays.
            let original_level = v.projection.lenses.and_then(|l| l.level);
            let detected = match (preview.is_some(), detected) {
                (true, Some(mut d)) if d.kind == crate::projection::ProjectionKind::DualFisheye => {
                    if let Some(lenses) = d.lenses.as_mut().filter(|l| l.level.is_none()) {
                        lenses.level = original_level;
                    }
                    Some(d)
                }
                (_, d) => d,
            };
            // A file without a fixed level takes the one from the track it already has (a preview
            // carries its original's).
            v.set_detected(detected);
        }
        let projection = self.apply_projection(keeps_view);
        let mut info = read_media_info(&self.mpv, path, tracks, &list, projection);
        info.insta360_missing_twin = insta.missing_twin || preview_missing_twin;
        info.insta360_missing_lens = insta.missing_lens || preview_missing_lens;
        info.insta360_preview = preview.is_some();
        if let Some((w, h)) = preview.as_ref().and_then(|p| p.1).or(insta.size) {
            (info.video_width, info.video_height) = (w, h);
        }
        // The file's own rotation metadata plus the user's override, so portrait clips fit upright.
        info.video_rotation = combined_rotation(info.video_rotation, prefs.rotation.unwrap_or_default());
        // The preview carries on from where the original was; the stored position is not applied.
        info.resume_position = if preview.is_some() || f.position_carried { None } else { self.apply_resume(key.as_deref(), &info) };
        f.key = key;
        f.guard = info.resume_position.map(|s| (s, Instant::now()));
        f.pending = Some(info);
        f.chosen = Some(choice);
    }

    /// Samples the playback clock of a merged Insta360 file while it plays, and acts once when the
    /// PC falls behind. The X5 can play in real time for several seconds before it falls behind, so
    /// the watch runs as long as the file plays.
    fn watch_speed(&self) {
        let generation = {
            let f = lock(&self.file);
            match &f.watch {
                Some(w) if f.loaded && w.started && !w.ended && w.last_read.is_none_or(|t| t.elapsed() >= WATCH_INTERVAL) => {
                    w.generation
                }
                _ => return,
            }
        };
        let (paused, buffering, speed) = {
            let st = lock(&self.state);
            (st.paused, st.buffering, st.speed)
        };
        // While a seek runs mpv reports its target as the playback time; waiting for the network or
        // a disk is not this PC's decoding speed.
        let playing = !paused && !buffering && self.mpv.get_property_bool("seeking").is_ok_and(|s| !s);
        let sample = playing
            .then(|| {
                let playback = self.mpv.get_property_f64("playback-time").ok()?;
                // Taken after the read, which waits while mpv is busy with a frame.
                let wall = monotonic_seconds();
                let avsync = self.mpv.get_property_f64("avsync").unwrap_or(0.0);
                // The count is cumulative; when the read fails keep the previous value so a failed
                // read does not look like a reset.
                let dropped = self
                    .mpv
                    .get_property_f64("frame-drop-count")
                    .unwrap_or_else(|_| lock(&self.file).watch.as_ref().map_or(0.0, |w| w.last_dropped));
                Some(Sample { wall, playback, avsync, speed, dropped })
            })
            .flatten();
        let verdict = {
            let mut f = lock(&self.file);
            let Some(w) = f.watch.as_mut().filter(|w| w.generation == generation) else { return };
            w.last_read = Some(Instant::now());
            let Some(s) = sample else {
                // Not playing (or no clock): the window starts again when playback does.
                w.window.clear();
                return;
            };
            w.last_dropped = s.dropped;
            let verdict = w.window.push(s);
            if verdict == Verdict::TooSlow {
                log::info!("this PC plays the Insta360 file at less than real time");
                // Acted on once per opened file.
                f.watch = None;
            }
            verdict
        };
        if verdict == Verdict::TooSlow {
            self.on_too_slow(generation);
        }
    }

    /// The PC cannot play the Insta360 file of `generation` in real time: switch to its LRV preview
    /// when one sits next to it (same position, same view direction), else keep playing and tell the
    /// listener. The verdict can arrive after another file was loaded: it is dropped then.
    fn on_too_slow(&self, generation: u64) {
        let Some(plan) = ({
            let mut f = lock(&self.file);
            // A verdict about a file that is gone, or about one whose preview already failed (the
            // notice was given then), does nothing.
            if f.generation != generation || f.preview_failed {
                return;
            }
            // Acted on once per opened file, whoever decided.
            f.watch = None;
            f.merged_plan.clone()
        }) else {
            return;
        };
        if !self.switch_to_preview(&plan, generation) {
            self.notify_slow(generation);
        }
    }

    /// Tells the listener that playback is slow, unless the file changed since the verdict.
    fn notify_slow(&self, generation: u64) {
        if lock(&self.file).generation == generation {
            self.call_listener("on_slow_playback", |l| l.on_slow_playback());
        }
    }

    /// True when the LRV preview of the file `plan` opened (`generation`) is now loading.
    fn switch_to_preview(&self, plan: &insta360_open::OpenPlan, generation: u64) -> bool {
        // The preview was found when the file was opened: no disk is read here.
        let Some(lrv) = plan.preview.clone() else { return false };
        // The preview is one picture with both circles: no graph, only the start position.
        let mut preview_plan = insta360_open::OpenPlan {
            main: lrv.clone(),
            options: String::new(),
            missing_twin: false,
            missing_lens: false,
            merged_size: None,
            merged: false,
            preview: None,
        };
        // Read before the file lock: no lock is held while mpv is asked.
        let cast = self.read_cast_media().ok();
        let mut f = lock(&self.file);
        if f.generation != generation || f.preview.is_some() || f.preview_failed || !f.loaded {
            return false;
        }
        // Read under the file lock, which `set_ab_loop` holds while it changes the loop, so the two
        // ends read belong to one loop.
        let carried = Carried::read(&self.mpv);
        // The path as mpv reports it for the loaded file, which is what the listener was told.
        let (position, reported) = {
            let st = lock(&self.state);
            (st.position.max(0.0), st.path.clone())
        };
        let Some(identity) = reported.or_else(|| path_str(&plan.main).ok().map(str::to_owned)) else { return false };
        preview_plan.options = format!("start={position:.3}");
        let (size, missing_twin, missing_lens) = (f.insta.size, f.insta.missing_twin, f.insta.missing_lens);
        let (track, dynamic) = {
            let v = lock(&self.v360);
            (v.track.clone().filter(|(g, _)| *g == generation).map(|(_, t)| t), v.dynamic)
        };
        let playlist = None;
        // The manual projection choice belongs to the recording, not to the file mpv plays: it
        // stays, and so does a choice made while the preview loads.
        if let Err(e) = self.load_file(&mut f, &lrv, playlist, Some(preview_plan), true) {
            log::warn!("cannot switch to the preview {}: {e}", lrv.display());
            return false;
        }
        // The preview is the same recording on the same clock: it keeps the original's track (and,
        // when the original had no fixed level, the level from it once its metadata is read).
        if let Some(track) = track {
            let mut v = lock(&self.v360);
            v.track = Some((f.generation, track));
            v.dynamic = dynamic;
            v.follow_track(f.generation, position);
        }
        f.preview = Some(PreviewSwitch {
            identity,
            size,
            missing_twin,
            missing_lens,
            holds: carried.clone(),
            carried: Some(carried),
            original: plan.clone(),
            position,
            cast,
        });
        true
    }

    /// The LRV preview failed to load (or to play): load the original again at the same position and
    /// tell the listener that playback is slow, once the file has loaded. The preview is not tried a
    /// second time for this file. False when no preview was playing or the original cannot be loaded.
    /// `loaded`: the preview had loaded before it failed (its position is then the failure position).
    /// Runs under the file lock taken by the caller, which read `loaded` under the same lock.
    fn recover_from_failed_preview(&self, f: &mut FileCtx, loaded: bool) -> bool {
        let Some(p) = f.preview.as_mut() else { return false };
        let mut plan = p.original.clone();
        // What the preview holds now: the original's loop and subtitles, with the changes made
        // while the preview played.
        let returned = Returned { carried: Some(p.holds.clone()) };
        let position = if loaded { lock(&self.state).position.max(0.0) } else { p.position };
        let main = plan.main.clone();
        plan.options = format!("{},start={position:.3}", plan.options);
        log::warn!("the LRV preview cannot play: loading {} again at {position:.1} s", main.display());
        // As for the preview: the projection choice made on the recording stays with it.
        if let Err(e) = self.load_file(f, &main, None, Some(plan), true) {
            log::warn!("cannot load the original again: {e}");
            return false;
        }
        // The slow verdict was acted on: no second one, no second preview.
        f.watch = None;
        f.preview_failed = true;
        f.position_carried = true;
        f.slow_notice_pending = true;
        f.returned = Some(returned);
        true
    }

    fn call_listener<F: FnOnce(&dyn PlayerListener)>(&self, what: &str, f: F) {
        guarded(what, || f(self.listener.as_ref()));
    }

    fn notify_state(&self) {
        let snapshot = lock(&self.state).clone();
        self.call_listener("on_state_changed", |l| l.on_state_changed(snapshot));
    }

    fn record_resume(&self, f: &FileCtx) {
        if !f.loaded || f.eof_notified || f.guard.is_some() || !lock(&self.settings).remember_position {
            return;
        }
        let (Some(key), Some(kind)) = (f.key.as_deref(), f.kind) else { return };
        let (position, duration) = {
            let st = lock(&self.state);
            (st.position, st.duration)
        };
        if self.resume_rules(kind).accepts_duration(duration) && position.is_finite() && position >= 0.0 {
            lock(&self.resume).set(key, position, duration);
        }
    }

    fn flush_resume(&self) {
        if let Err(e) = lock(&self.resume).flush() {
            log::warn!("cannot save resume data: {e}");
        }
    }

    fn save_resume(&self) {
        self.record_resume(&lock(&self.file));
        self.flush_resume();
    }

    fn stop_and_save(&self) {
        {
            let f = lock(&self.file);
            if self.stop.swap(true, Ordering::SeqCst) {
                return;
            }
            self.record_resume(&f);
        }
        self.cancel_level_track();
        self.flush_resume();
    }

    fn run(self: Arc<Self>) {
        let mut last_save = Instant::now();
        while !self.stop.load(Ordering::SeqCst) {
            {
                let mut w = lock(&self.wake);
                if !*w {
                    w = self.wake_cv.wait_timeout(w, Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner()).0;
                }
                *w = false;
            }
            if self.stop.load(Ordering::SeqCst) {
                break;
            }
            let mut dirty = false;
            loop {
                match self.mpv.wait_event(Duration::ZERO) {
                    MpvEvent::None => break,
                    MpvEvent::Shutdown => {
                        self.stop_and_save();
                        break;
                    }
                    ev => self.handle(ev, &mut dirty),
                }
            }
            if dirty {
                self.notify_state();
            }
            self.start_level_track();
            let notice = lock(&self.projection_notice).take();
            if let Some((generation, p)) = notice
                && generation == lock(&self.file).generation
            {
                self.call_listener("on_projection_changed", |l| l.on_projection_changed(p));
            }
            self.expire_guard();
            self.watch_speed();
            if last_save.elapsed() >= SAVE_INTERVAL {
                last_save = Instant::now();
                let paused = lock(&self.state).paused;
                if paused {
                    self.flush_resume();
                } else {
                    self.save_resume();
                }
            }
        }
    }

    /// Starts building the up track a loaded file asked for ([`FileCtx::level_request`]) on its
    /// own thread: it reads the whole motion record, which must not hold up the events. One loader
    /// works at a time: the new one waits for the one before it, which was cancelled when its file
    /// stopped playing, to finish.
    fn start_level_track(self: &Arc<Self>) {
        let Some((generation, path)) = lock(&self.file).level_request.take() else { return };
        let mut slot = lock(&self.level_loader);
        let previous = slot.take();
        if let Some(p) = &previous {
            p.cancel.store(true, Ordering::SeqCst);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let me = Arc::downgrade(self);
        let flag = Arc::clone(&cancel);
        let spawned = std::thread::Builder::new().name("lanterna-level-track".into()).spawn(move || {
            if let Some(p) = previous {
                let _ = p.thread.join();
            }
            let started = Instant::now();
            let cancelled = || flag.load(Ordering::SeqCst);
            let track = catch_unwind(AssertUnwindSafe(|| projection::level_track(&path, &cancelled))).unwrap_or(None);
            match (track, me.upgrade()) {
                (Some(track), Some(s)) => {
                    log::info!("continuous level of {} built in {:?} ({:.1} s)", path.display(), started.elapsed(), track.end() - track.start());
                    s.store_track(generation, Arc::new(track));
                }
                (None, _) if cancelled() => log::info!("continuous level of {} cancelled", path.display()),
                (None, _) => log::info!("no continuous level for {}", path.display()),
                _ => {}
            }
        });
        match spawned {
            Ok(thread) => *slot = Some(LevelLoader { cancel, thread }),
            Err(e) => log::warn!("cannot start the continuous level: {e}"),
        }
    }

    /// Stops the continuous level being built (another file loads, or the player stops); the
    /// thread ends at its next check and is joined by the next loader.
    fn cancel_level_track(&self) {
        if let Some(l) = lock(&self.level_loader).as_ref() {
            l.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// The up track of the file `generation` is ready: it replaces the fixed level from the
    /// current position on, unless another file was loaded meanwhile. When the file had no fixed
    /// level, the listener hears of the projection again, which now can be levelled.
    fn store_track(&self, generation: u64, track: Arc<UpTrack>) {
        let adopted = {
            let f = lock(&self.file);
            let position = lock(&self.state).position;
            lock(&self.v360).adopt_track(f.generation, generation, track, position)
        };
        if adopted == Adopted::Stale {
            return;
        }
        *lock(&self.view_dirty) = true;
        self.view_cv.notify_one();
        if let Adopted::Levelled(p) = adopted {
            *lock(&self.projection_notice) = Some((generation, *p));
            *lock(&self.wake) = true;
            self.wake_cv.notify_one();
        }
        self.repaint();
    }

    /// The time hook of the continuous level: follows the track to playback time `t` of the file
    /// `generation` and wakes the view thread when the level moved.
    fn follow_level(&self, generation: u64, t: f64) {
        if lock(&self.v360).follow_track(generation, t) {
            *lock(&self.view_dirty) = true;
            self.view_cv.notify_one();
            self.repaint();
        }
    }

    /// Asks the host of the render API to draw again: the picture it projects changed (the level)
    /// though mpv has no new frame. The shader path needs nothing (the view thread pushes the
    /// options and mpv redraws).
    fn repaint(&self) {
        if let Some(host) = lock(&self.render_host).as_ref() {
            guarded("RenderHost::on_frame_ready", || host.on_frame_ready());
        }
    }

    fn expire_guard(&self) {
        let mut f = lock(&self.file);
        if f.guard.is_some_and(|(_, at)| at.elapsed() > RESUME_GUARD) {
            f.guard = None;
        }
    }

    fn handle(&self, ev: MpvEvent, dirty: &mut bool) {
        match ev {
            MpvEvent::StartFile => {
                let mut f = lock(&self.file);
                f.loaded = false;
                f.observed_tracks = None;
                let mut st = lock(&self.state);
                st.position = 0.0;
                st.duration = 0.0;
                st.eof_reached = false;
                st.audio_track = None;
                st.subtitle_track = None;
                st.buffered = 0.0;
                *dirty = true;
            }
            MpvEvent::Hook { name, id } => {
                if name == HOOK_PRELOADED
                    && catch_unwind(AssertUnwindSafe(|| self.on_preloaded())).is_err()
                {
                    log::error!("panic in the {name} hook");
                }
                // Always release mpv, whatever happened above.
                if let Err(e) = self.mpv.hook_continue(id) {
                    log::warn!("cannot continue hook {name}: {e}");
                }
            }
            MpvEvent::FileLoaded => {
                self.on_file_loaded();
                *dirty = true;
            }
            MpvEvent::EndFile { reason, error } => self.on_end_file(reason, error, dirty),
            MpvEvent::PlaybackRestart => {
                // Tell the listener first: it marks the first frame, and the property read below
                // is a round trip to mpv's busy playloop.
                self.call_listener("on_playback_restarted", |l| l.on_playback_restarted());
                // The speed window starts again after every seek and start. A restart before the file
                // loaded belongs to the previous file.
                {
                    let mut f = lock(&self.file);
                    let loaded = f.loaded;
                    if let Some(w) = f.watch.as_mut() {
                        w.started |= loaded;
                        w.window.clear();
                    }
                }
                self.refresh_dialogue_filter();
                // Every restart is a completed seek (or the start of playback): refresh the position
                // even when a seek flag was already consumed by an earlier restart, because mpv does
                // not reliably emit a time-pos change after a seek while paused and back-to-back
                // seeks can leave `seek_flag` set only once. A pending resume guard owns the position:
                // the restart of the load's own seek to the stored position may still report the
                // start, so the position is left alone while the guard runs. The level follows the
                // reported time either way: it is the frame on screen.
                let (seeked, guarded) = {
                    let mut f = lock(&self.file);
                    (std::mem::take(&mut f.seek_flag), f.guard.is_some())
                };
                if let Ok(pos) = self.mpv.get_property_f64("time-pos") {
                    if !guarded {
                        lock(&self.state).position = pos;
                        *dirty = true;
                    }
                    // A seek lands on a new moment of the ride: level it at once.
                    let generation = lock(&self.file).generation;
                    self.follow_level(generation, pos);
                }
                if seeked {
                    self.save_resume();
                }
            }
            MpvEvent::PropertyChange { name, value, .. } => {
                if name == "track-list" {
                    self.on_track_list(&value);
                } else if self.on_property(&name, &value) {
                    *dirty = true;
                }
                if matches!(name.as_str(), "pause" | "speed")
                    && let Some(w) = lock(&self.file).watch.as_mut()
                {
                    w.window.clear();
                }
                if matches!(name.as_str(), "aid" | AUDIO_SOURCE_CHANNELS | AUDIO_OUTPUT_CHANNELS) {
                    self.refresh_dialogue_filter();
                }
            }
            MpvEvent::LogMessage { prefix, level, text } => {
                log::log!(target: "mpv", log_level(&level), "[{prefix}] {}", text.trim_end());
            }
            MpvEvent::CommandReply { reply_id, error: Some(e) } => {
                log::warn!("async mpv command {reply_id} failed: {e}");
            }
            _ => {}
        }
    }

    fn on_property(&self, name: &str, value: &MpvNode) -> bool {
        // The LRV preview reports the original's path. Taken before the state lock (file, then state).
        let identity = if name == "path" { lock(&self.file).preview.as_ref().map(|p| p.identity.clone()) } else { None };
        let mut notify_eof = false;
        let mut save_now = false;
        let mut rearm_watch = false;
        {
            let mut st = lock(&self.state);
            match (name, value) {
                ("time-pos", MpvNode::Double(v)) => {
                    st.position = *v;
                    drop(st);
                    let generation = {
                        let mut f = lock(&self.file);
                        if f.guard.is_some_and(|(target, _)| (*v - target).abs() < 5.0) {
                            f.guard = None;
                        }
                        f.generation
                    };
                    self.follow_level(generation, *v);
                    return true;
                }
                ("duration", MpvNode::Double(v)) => st.duration = *v,
                ("pause", MpvNode::Flag(v)) => {
                    save_now = *v && !st.paused;
                    st.paused = *v;
                }
                ("volume", MpvNode::Double(v)) => st.volume = *v,
                ("mute", MpvNode::Flag(v)) => st.muted = *v,
                ("speed", MpvNode::Double(v)) => st.speed = *v,
                ("aid", v) => st.audio_track = track_id(v),
                ("sid", v) => st.subtitle_track = track_id(v),
                ("eof-reached", MpvNode::Flag(v)) => {
                    st.eof_reached = *v;
                    notify_eof = *v;
                    rearm_watch = !*v;
                }
                ("paused-for-cache", MpvNode::Flag(v)) => st.buffering = *v,
                ("demuxer-cache-time", MpvNode::Double(v)) => {
                    if (*v - st.buffered).abs() < 0.5 {
                        return false;
                    }
                    st.buffered = *v;
                }
                ("path", MpvNode::String(v)) => st.path = Some(identity.unwrap_or_else(|| v.clone())),
                ("path", MpvNode::None) => st.path = None,
                _ => return false,
            }
        }
        if rearm_watch {
            // Playing again after the end (a seek back): the speed watch looks at it again.
            if let Some(w) = lock(&self.file).watch.as_mut() {
                w.ended = false;
                w.window.clear();
            }
        }
        if save_now {
            self.save_resume();
        }
        if notify_eof {
            self.on_eof();
        }
        true
    }

    /// Playback reached the end of the file (`keep-open` keeps the player alive on the last frame).
    fn on_eof(&self) {
        {
            let mut f = lock(&self.file);
            if !f.loaded {
                return;
            }
            // The speed watch rests at every end, also at one reached again after a seek back
            // (the listener hears of the first only).
            if let Some(w) = f.watch.as_mut() {
                w.ended = true;
            }
            if f.eof_notified {
                return;
            }
            f.eof_notified = true;
            if let Some(key) = f.key.as_deref() {
                lock(&self.resume).clear_position(key);
            }
        }
        self.flush_resume();
        self.call_listener("on_end_of_file", |l| l.on_end_of_file(EndReason::Eof));
    }

    fn on_end_file(&self, reason: EndFileReason, error: Option<String>, dirty: &mut bool) {
        match reason {
            EndFileReason::Eof => self.on_eof(),
            EndFileReason::Error => {
                let recovered = {
                    let mut f = lock(&self.file);
                    let was_loaded = std::mem::replace(&mut f.loaded, false);
                    self.recover_from_failed_preview(&mut f, was_loaded)
                };
                if recovered {
                    *dirty = true;
                    return;
                }
                let msg = error.unwrap_or_else(|| "unknown error".to_string());
                self.call_listener("on_error", |l| l.on_error(format!("cannot play file: {msg}")));
                self.call_listener("on_end_of_file", |l| l.on_end_of_file(EndReason::Error));
            }
            EndFileReason::Quit => {
                self.call_listener("on_end_of_file", |l| l.on_end_of_file(EndReason::Quit));
            }
            // Stop is caused by our own loadfile/replace; nothing to report.
            EndFileReason::Stop | EndFileReason::Redirect | EndFileReason::Unknown(_) => {}
        }
        *dirty = true;
    }

    /// FILE_LOADED publishes the information prepared by the hook unless another load superseded it.
    fn on_file_loaded(&self) {
        let loaded_at = Instant::now();
        let info = {
            let mut f = lock(&self.file);
            let Some(mut info) = f.pending.take() else { return };
            info.loaded_at = loaded_at;
            // Tracks added between the hook and now (sub-auto) are already in the observed list.
            if let Some(t) = &f.observed_tracks
                && !t.is_empty()
            {
                info.tracks = t.clone();
            }
            if info.video_width == 0 && info.kind == MediaKind::Video {
                // Rare: the demuxer gave no size. Only this case asks mpv synchronously.
                info.video_width = self.mpv.get_property_i64("width").unwrap_or(0).max(0) as u32;
                info.video_height = self.mpv.get_property_i64("height").unwrap_or(0).max(0) as u32;
            }
            f.loaded = true;
            f.kind = Some(info.kind);
            f.eof_notified = false;
            f.tracks = info.tracks.clone();
            let mut st = lock(&self.state);
            if info.path.is_empty() {
                info.path = st.path.clone().unwrap_or_default();
                f.key = file_key(Path::new(&info.path)).ok();
            }
            if info.duration > 0.0 {
                st.duration = info.duration;
            }
            if let Some(start) = info.resume_position {
                st.position = start;
            }
            if let Some(c) = f.chosen.take() {
                st.audio_track = c.audio;
                st.subtitle_track = c.subtitle;
            }
            drop(st);
            // A levelled Insta360 picture gets its continuous level built in the background,
            // unless the preview carried the original's.
            let wants_track = {
                let v = lock(&self.v360);
                v.detected.is_some_and(|p| p.kind == ProjectionKind::DualFisheye) && v.track.as_ref().is_none_or(|(g, _)| *g != f.generation)
            };
            if wants_track && let Some(source) = f.level_source.clone() {
                f.level_request = Some((f.generation, source));
            }
            // Put back under the lock that marked the file loaded, so neither another load nor a
            // loop the user sets meanwhile meets it half done, and before the listener hears of the
            // file, so no command it sends meets the preview (or the original loaded again) without
            // the loop and subtitles it had. The subtitles reach the listener as a track change
            // after this event.
            let carried = f.preview.as_mut().and_then(|p| p.carried.take()).or_else(|| f.returned.as_mut().and_then(|r| r.carried.take()));
            if let Some(carried) = carried {
                carried.apply(&self.mpv);
            }
            (info, f.generation)
        };
        let (info, generation) = info;
        self.call_listener("on_file_loaded", |l| l.on_file_loaded(info));
        let notice = {
            let mut f = lock(&self.file);
            f.generation == generation && std::mem::take(&mut f.slow_notice_pending)
        };
        if notice {
            self.notify_slow(generation);
        }
    }

    /// `track-list` changed: remember it, and tell the listener when the loaded file's tracks differ
    /// from what it knows.
    fn on_track_list(&self, value: &MpvNode) {
        let tracks = visible_tracks(parse_tracks(value), lock(&self.file).insta);
        let changed = {
            let mut f = lock(&self.file);
            // The added subtitles of a loaded preview, for the original if the preview fails.
            if f.loaded
                && let Some(p) = f.preview.as_mut()
            {
                p.holds.subtitles = external_subtitles(value);
            }
            f.observed_tracks = Some(tracks.clone());
            let changed = f.loaded && f.tracks != tracks;
            if changed {
                f.tracks = tracks.clone();
            }
            changed
        };
        if changed {
            self.call_listener("on_tracks_changed", |l| l.on_tracks_changed(tracks));
        }
    }
}

/// mpv's `hwdec` for the user's hardware decoding setting.
fn hwdec_value(on: bool) -> &'static str {
    if on { "auto-safe" } else { "no" }
}

/// With both lenses merged by a filter graph the audio comes from the first file; the audio of the
/// other file (an external track) is not in the graph, so it is not offered.
fn visible_tracks(mut tracks: Vec<Track>, insta: InstaFile) -> Vec<Track> {
    if insta.merged {
        tracks.retain(|t| !(t.external && t.kind == TrackKind::Audio));
    }
    tracks
}

/// Seconds on a clock that only moves forward.
fn monotonic_seconds() -> f64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

fn spawn_detection(path: &Path) -> Option<Receiver<Option<Projection>>> {
    if !projection::applies_to(path) {
        return None;
    }
    let (tx, rx) = channel();
    let p = path.to_path_buf();
    std::thread::Builder::new()
        .name("lanterna-detect".into())
        .spawn(move || {
            let _ = tx.send(catch_unwind(|| projection::detect(&p)).unwrap_or(None));
        })
        .ok()?;
    Some(rx)
}

fn restore_options(mpv: &Mpv, saved: &[(&'static str, String)]) {
    for (name, value) in saved {
        if let Err(e) = mpv.set_property_string(name, value) {
            log::warn!("cannot restore {name}={value}: {e}");
        }
    }
}

fn log_level(level: &str) -> log::Level {
    match level {
        "fatal" | "error" => log::Level::Error,
        "warn" => log::Level::Warn,
        "info" => log::Level::Info,
        "v" | "debug" => log::Level::Debug,
        _ => log::Level::Trace,
    }
}

/// `aid`/`sid` arrive as `"no"`, `"auto"` or a number string.
fn track_id(v: &MpvNode) -> Option<i64> {
    match v {
        MpvNode::String(s) => s.parse().ok(),
        MpvNode::Int(i) => Some(*i),
        _ => None,
    }
}

fn read_media_info(mpv: &Mpv, path: String, tracks: Vec<Track>, list: &MpvNode, projection: Projection) -> MediaInfo {
    let chapters = mpv.get_property_node("chapter-list").map(|n| parse_chapters(&n)).unwrap_or_default();
    let metadata = mpv.get_property_node("metadata").unwrap_or(MpvNode::None);
    let tags: Vec<_> = match &metadata {
        MpvNode::Map(pairs) => pairs.iter().filter_map(|(key, value)| Some((key.as_str(), value.as_str()?))).collect(),
        _ => Vec::new(),
    };
    let (artist, album) = artist_and_album(&tags);
    let (w, h) = video_size_from_tracks(list);
    MediaInfo {
        path,
        duration: mpv.get_property_f64("duration").unwrap_or(0.0).max(0.0),
        title: mpv.get_property_string("media-title").ok().filter(|t| !t.is_empty()),
        kind: media_kind_from_tracks(&tracks),
        artist: artist.map(str::to_owned),
        album: album.map(str::to_owned),
        video_width: w,
        video_height: h,
        video_rotation: rotation_from_tracks(list),
        tracks,
        chapters,
        resume_position: None,
        projection,
        insta360_missing_twin: false,
        insta360_missing_lens: false,
        insta360_preview: false,
        loaded_at: Instant::now(),
    }
}

pub(crate) fn media_kind_from_tracks(tracks: &[Track]) -> MediaKind {
    if tracks.iter().any(|t| t.kind == TrackKind::Video && !t.albumart) {
        MediaKind::Video
    } else {
        MediaKind::Audio
    }
}

fn artist_and_album<'a>(tags: &[(&str, &'a str)]) -> (Option<&'a str>, Option<&'a str>) {
    let find = |name| {
        tags.iter().find(|(key, value)| key.eq_ignore_ascii_case(name) && !value.is_empty()).map(|(_, value)| *value)
    };
    let artist = find("artist").or_else(|| find("album_artist")).or_else(|| find("album artist"));
    (artist, find("album"))
}

fn video_size_from_tracks(list: &MpvNode) -> (u32, u32) {
    for t in list.as_array().unwrap_or(&[]) {
        if t.get("type").and_then(MpvNode::as_str) == Some("video") && t.get("albumart").and_then(MpvNode::as_bool) != Some(true) {
            let w = t.get("demux-w").and_then(MpvNode::as_i64).unwrap_or(0).max(0) as u32;
            let h = t.get("demux-h").and_then(MpvNode::as_i64).unwrap_or(0).max(0) as u32;
            if w > 0 && h > 0 {
                return (w, h);
            }
        }
    }
    (0, 0)
}

/// Clockwise rotation from the container metadata of the first real video track.
fn rotation_from_tracks(list: &MpvNode) -> u32 {
    list.as_array()
        .unwrap_or(&[])
        .iter()
        .find(|t| t.get("type").and_then(MpvNode::as_str) == Some("video") && t.get("albumart").and_then(MpvNode::as_bool) != Some(true))
        .and_then(|t| t.get("demux-rotation").and_then(MpvNode::as_i64))
        .map_or(0, |degrees| degrees.rem_euclid(360) as u32)
}

/// Converts mpv's `track-list` into tracks, skipping unknown kinds and malformed entries.
pub(crate) fn parse_tracks(list: &MpvNode) -> Vec<Track> {
    list.as_array()
        .unwrap_or(&[])
        .iter()
        .filter_map(|t| {
            let kind = match t.get("type")?.as_str()? {
                "video" => TrackKind::Video,
                "audio" => TrackKind::Audio,
                "sub" => TrackKind::Subtitle,
                _ => return None,
            };
            let text = |k: &str| t.get(k).and_then(MpvNode::as_str).filter(|s| !s.is_empty()).map(str::to_string);
            let flag = |k: &str| t.get(k).and_then(MpvNode::as_bool).unwrap_or(false);
            Some(Track {
                id: t.get("id")?.as_i64()?,
                kind,
                title: text("title"),
                lang: text("lang"),
                codec: text("codec"),
                default: flag("default"),
                forced: flag("forced"),
                external: flag("external"),
                albumart: flag("albumart"),
            })
        })
        .collect()
}

/// Converts mpv's `chapter-list`.
pub(crate) fn parse_chapters(list: &MpvNode) -> Vec<Chapter> {
    list.as_array()
        .unwrap_or(&[])
        .iter()
        .filter_map(|c| {
            Some(Chapter {
                title: c.get("title").and_then(MpvNode::as_str).unwrap_or("").to_string(),
                start: c.get("time")?.as_f64()?,
            })
        })
        .collect()
}

/// mpv's default bottom subtitle margin (`sub-margin-y`), in pixels of a 720-pixel-high window.
const DEFAULT_SUB_MARGIN_720: f64 = 22.0;

/// The `sub-pos` value (percent of the window height from the top, 100 = default) that lifts
/// subtitles so they clear an `inset_px` strip at the bottom of a window `window_height_px` high.
fn subtitle_pos_for_inset(inset_px: Option<u32>, window_height_px: u32) -> i64 {
    let Some(inset) = inset_px.filter(|_| window_height_px > 0) else { return 100 };
    let h = f64::from(window_height_px);
    let raise = f64::from(inset) - DEFAULT_SUB_MARGIN_720 * h / 720.0;
    if raise <= 0.0 {
        return 100;
    }
    (100.0 - (raise * 100.0 / h).ceil()).clamp(0.0, 100.0) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_speed_watch_waits_for_the_first_frame() {
        let w = SpeedWatch::new(3);
        assert!(!w.started, "readings before the first frame measure loading, not playback");
        assert_eq!(w.generation, 3);
    }

    fn levelled_view(track: Option<(u64, Arc<UpTrack>)>) -> V360 {
        let lenses = crate::projection::DualFisheye::nominal(190.0).with_level(Some("Insta360 X5"), (10752, 5376), [-1.0, 0.0, 0.0]);
        let projection = Projection::dual_fisheye(lenses);
        V360 {
            override_: None,
            detected: Some(projection),
            projection,
            view: ViewState::initial(&projection),
            active: true,
            saved: Vec::new(),
            level: true,
            track,
            dynamic: None,
        }
    }

    /// The `eq_lv_*` values of shader options.
    fn level_in(opts: &str) -> Vec<f64> {
        (0..9).map(|i| opts.split(',').find_map(|kv| kv.strip_prefix(&format!("eq_lv_{}{}=", i / 3, i % 3))).expect("param").parse().expect("number")).collect()
    }

    fn rows(r: &Rotation) -> Vec<f64> {
        r.iter().flatten().copied().collect()
    }

    #[test]
    fn the_time_hook_levels_by_the_track_of_the_file_that_plays_only() {
        let tilt = 30f64.to_radians();
        let track = Arc::new(UpTrack::new(0.0, 1.0, vec![[0.0, 1.0, 0.0], [tilt.sin(), tilt.cos(), 0.0]]).expect("track"));
        // Until the track arrives the fixed level is shown.
        let mut v = levelled_view(None);
        let fixed = v.projection.lenses.and_then(|l| l.level).expect("fixed level");
        assert!(!v.follow_track(7, 0.5));
        assert_eq!(level_in(&v.opts()), rows(&fixed));
        // A track built for another file is never applied.
        let mut v = levelled_view(Some((6, Arc::clone(&track))));
        assert!(!v.follow_track(7, 0.5));
        assert_eq!(v.dynamic, None);
        assert_eq!(level_in(&v.opts()), rows(&fixed));
        // The file's own track: the level of the up at that moment replaces the fixed one.
        let mut v = levelled_view(Some((7, Arc::clone(&track))));
        assert!(v.follow_track(7, 0.5));
        let want = level_rotation(track.at(0.5)).expect("level");
        assert_eq!(v.dynamic, Some(want));
        assert!(level_in(&v.opts()).iter().zip(rows(&want)).all(|(a, b)| (a - b).abs() < 1e-6));
        // A move of less than LEVEL_PUSH_DEGREES is not pushed; a larger one is.
        assert!(!v.follow_track(7, 0.5 + 0.001));
        assert_eq!(v.dynamic, Some(want));
        assert!(v.follow_track(7, 0.6));
        // Seeking back to the start follows the track there.
        assert!(v.follow_track(7, 0.0));
        assert!(turn_degrees(&v.dynamic.expect("level"), &crate::projection::IDENTITY) < 1e-6);
        // With levelling off nothing is pushed, but the level stays current for when it comes back.
        v.level = false;
        assert!(!v.follow_track(7, 1.0));
        assert!((turn_degrees(&v.dynamic.expect("level"), &crate::projection::IDENTITY) - 30.0).abs() < 1e-6);
        assert_eq!(level_in(&v.opts()), rows(&crate::projection::IDENTITY));
        // A projection chosen by hand (not a dual fisheye) is not levelled either.
        v.level = true;
        v.projection = ProjectionOverride::Equirectangular { stereo: crate::projection::StereoLayout::Mono }.to_projection();
        assert!(!v.follow_track(7, 0.0));
        assert_eq!(level_in(&v.opts()), rows(&crate::projection::IDENTITY));
    }

    #[test]
    fn the_render_api_gets_the_level_the_shader_gets() {
        let tilt = 30f64.to_radians();
        let track = Arc::new(UpTrack::new(0.0, 1.0, vec![[0.0, 1.0, 0.0], [tilt.sin(), tilt.cos(), 0.0]]).expect("track"));
        let same = |v: &V360| {
            let host = rows(&v.render_level().unwrap_or(crate::projection::IDENTITY));
            let shader = level_in(&v.opts());
            assert!(host.iter().zip(&shader).all(|(a, b)| (a - b).abs() < 1e-6), "{host:?} {shader:?}");
        };
        // The fixed level, before the track arrives.
        let v = levelled_view(None);
        assert!(v.render_level().is_some());
        same(&v);
        // The continuous level, as it moves.
        let mut v = levelled_view(Some((7, track)));
        for t in [0.5, 1.0, 0.0] {
            v.follow_track(7, t);
            same(&v);
        }
        v.follow_track(7, 1.0);
        let fixed = v.projection.lenses.and_then(|l| l.level).expect("fixed level");
        assert!(turn_degrees(&v.render_level().expect("level"), &fixed) > 1.0, "the track's level, not the fixed one");
        // Levelling off: none.
        v.level = false;
        assert_eq!(v.render_level(), None);
        same(&v);
    }

    /// A dual fisheye whose first seconds were not still: no fixed level.
    fn unlevelled_view(track: Option<(u64, Arc<UpTrack>)>) -> V360 {
        let mut v = levelled_view(track);
        for p in [v.detected.as_mut(), Some(&mut v.projection)].into_iter().flatten() {
            if let Some(l) = p.lenses.as_mut() {
                l.level = None;
            }
        }
        v
    }

    fn tilted_track() -> Arc<UpTrack> {
        let tilt = 30f64.to_radians();
        Arc::new(UpTrack::new(0.0, 1.0, vec![[0.0, 1.0, 0.0], [tilt.sin(), tilt.cos(), 0.0]]).expect("track"))
    }

    #[test]
    fn a_track_arriving_for_a_file_without_a_fixed_level_levels_it_and_reports_the_projection() {
        let track = tilted_track();
        let want = level_rotation(track.at(1.0)).expect("level");
        // Built for a file that no longer plays: nothing changes, nothing is reported.
        let mut v = unlevelled_view(None);
        assert_eq!(v.adopt_track(8, 7, Arc::clone(&track), 1.0), Adopted::Stale);
        assert!(v.track.is_none() && v.dynamic.is_none());
        assert!(v.detected.and_then(|p| p.lenses).is_some_and(|l| l.level.is_none()));
        assert!(v.projection.lenses.is_some_and(|l| l.level.is_none()));
        // The playing file's track: the file now has a level, and the projection is reported with it.
        let Adopted::Levelled(reported) = v.adopt_track(7, 7, Arc::clone(&track), 1.0) else { panic!("a level to report") };
        assert_eq!(reported.lenses.and_then(|l| l.level), Some(want));
        assert_eq!(v.projection, *reported);
        assert_eq!(v.detected.and_then(|p| p.lenses).and_then(|l| l.level), Some(want));
        assert!(level_in(&v.opts()).iter().zip(rows(&want)).all(|(a, b)| (a - b).abs() < 1e-6));
        // A file with a fixed level keeps it in its metadata: nothing to report, the track is shown.
        let mut v = levelled_view(None);
        let fixed = v.detected.and_then(|p| p.lenses).and_then(|l| l.level);
        assert_eq!(v.adopt_track(7, 7, Arc::clone(&track), 1.0), Adopted::Kept);
        assert_eq!(v.detected.and_then(|p| p.lenses).and_then(|l| l.level), fixed);
        assert!(level_in(&v.opts()).iter().zip(rows(&want)).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn a_preview_carrying_the_track_of_an_original_without_a_fixed_level_is_levelled() {
        // What switch_to_preview leaves: the original's track under the preview's generation and
        // its current level, with the metadata cleared by the load.
        let track = tilted_track();
        let mut v = unlevelled_view(Some((9, Arc::clone(&track))));
        v.detected = None;
        v.dynamic = None;
        v.follow_track(9, 1.0);
        let want = level_rotation(track.at(1.0)).expect("level");
        // The preview's metadata is read: a dual fisheye without a fixed level of its own.
        let preview = unlevelled_view(None).detected;
        v.set_detected(preview);
        assert_eq!(v.detected.and_then(|p| p.lenses).and_then(|l| l.level), Some(want));
        // The projection in effect (what MediaInfo reports and the level toggle reads) has it.
        let effective = v.effective();
        assert_eq!(effective.lenses.and_then(|l| l.level), Some(want));
        // Without a track the metadata is taken as it is.
        let mut v = unlevelled_view(None);
        v.set_detected(preview);
        assert!(v.effective().lenses.is_some_and(|l| l.level.is_none()));
    }

    #[test]
    fn a_failed_load_keeps_the_state_of_the_file_still_playing() {
        let playing = InstaFile { merged: true, missing_twin: true, missing_lens: false, size: Some((10, 5)) };
        let kept = InstaFile::after_load(playing, InstaFile::default(), false);
        assert!(kept.merged && kept.missing_twin && kept.size == Some((10, 5)));
        assert!(!InstaFile::after_load(playing, InstaFile::default(), true).merged);
    }

    #[test]
    fn a_file_without_an_insta360_plan_has_no_merged_state() {
        let none = InstaFile::from_plan(None);
        assert!(!none.merged && !none.missing_twin && none.size.is_none());
    }

    fn map(items: Vec<(&str, MpvNode)>) -> MpvNode {
        MpvNode::Map(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }

    #[test]
    fn the_preview_carries_the_added_subtitle_files_in_track_order() {
        let sub = |id: i64, external: bool, file: &str, title: &str, selected: bool| {
            map(vec![
                ("type", MpvNode::String("sub".into())),
                ("id", MpvNode::Int(id)),
                ("external", MpvNode::Flag(external)),
                ("external-filename", MpvNode::String(file.into())),
                ("title", MpvNode::String(title.into())),
                ("selected", MpvNode::Flag(selected)),
            ])
        };
        let list = MpvNode::Array(vec![
            map(vec![("type", MpvNode::String("video".into())), ("id", MpvNode::Int(1))]),
            sub(1, false, "", "embedded", false),
            sub(2, true, "C:/a b/speech.srt", "Speech", false),
            sub(3, true, "C:/x.ass", "", true),
            sub(4, true, "", "no file", false),
        ]);
        assert_eq!(
            external_subtitles(&list),
            vec![
                CarriedSubtitle { path: "C:/a b/speech.srt".into(), title: Some("Speech".into()), selected: false },
                CarriedSubtitle { path: "C:/x.ass".into(), title: None, selected: true },
            ]
        );
        assert!(external_subtitles(&MpvNode::None).is_empty());
    }

    #[test]
    fn rotation_adds_source_and_user_modulo_a_turn() {
        assert_eq!(combined_rotation(0, 0), 0);
        assert_eq!(combined_rotation(90, 0), 90);
        assert_eq!(combined_rotation(90, 90), 180);
        assert_eq!(combined_rotation(270, 180), 90);
    }

    #[test]
    fn container_rotation_comes_from_the_first_real_video_track() {
        let video = |rot: i64, cover: bool| {
            map(vec![("type", MpvNode::String("video".into())), ("albumart", MpvNode::Flag(cover)), ("demux-rotation", MpvNode::Int(rot))])
        };
        assert_eq!(rotation_from_tracks(&MpvNode::Array(vec![video(90, true), video(270, false)])), 270);
        assert_eq!(rotation_from_tracks(&MpvNode::Array(vec![video(-90, false)])), 270);
        assert_eq!(rotation_from_tracks(&MpvNode::Array(vec![map(vec![("type", MpvNode::String("video".into()))])])), 0);
        assert_eq!(rotation_from_tracks(&MpvNode::None), 0);
    }

    #[test]
    fn parses_track_list_and_ignores_garbage() {
        let list = MpvNode::Array(vec![
            map(vec![("type", MpvNode::String("audio".into())), ("id", MpvNode::Int(2)), ("lang", MpvNode::String("ita".into())), ("default", MpvNode::Flag(true))]),
            map(vec![("type", MpvNode::String("sub".into())), ("id", MpvNode::Int(1)), ("forced", MpvNode::Flag(true)), ("external", MpvNode::Flag(true))]),
            map(vec![("type", MpvNode::String("weird".into())), ("id", MpvNode::Int(9))]),
            map(vec![("type", MpvNode::String("audio".into()))]),
            MpvNode::None,
        ]);
        let t = parse_tracks(&list);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].kind, TrackKind::Audio);
        assert_eq!(t[0].lang.as_deref(), Some("ita"));
        assert!(t[0].default);
        assert!(t[1].forced && t[1].external);
        assert_eq!(parse_tracks(&MpvNode::None), vec![]);
    }

    #[test]
    fn only_a_real_video_track_makes_media_video() {
        let list = MpvNode::Array(vec![
            map(vec![("type", MpvNode::String("audio".into())), ("id", MpvNode::Int(1))]),
            map(vec![("type", MpvNode::String("video".into())), ("id", MpvNode::Int(1)), ("albumart", MpvNode::Flag(true))]),
            map(vec![("type", MpvNode::String("video".into())), ("id", MpvNode::Int(2))]),
        ]);
        let tracks = parse_tracks(&list);
        assert!(tracks[1].albumart);
        assert!(!tracks[2].albumart);
        assert_eq!(media_kind_from_tracks(&[]), MediaKind::Audio);
        assert_eq!(media_kind_from_tracks(&tracks[..1]), MediaKind::Audio);
        assert_eq!(media_kind_from_tracks(&tracks[..2]), MediaKind::Audio);
        assert_eq!(media_kind_from_tracks(&tracks), MediaKind::Video);
    }

    #[test]
    fn metadata_prefers_artist_then_album_artist_and_ignores_empty_tags() {
        let tags = [("ALBUM_ARTIST", "Various"), ("ARTIST", "Lanterna"), ("Album", "Samples")];
        assert_eq!(artist_and_album(&tags), (Some("Lanterna"), Some("Samples")));
        let tags = [("Artist", ""), ("Album Artist", "Compilation"), ("ALBUM", "")];
        assert_eq!(artist_and_album(&tags), (Some("Compilation"), None));
        let tags = [("album artist", "Other"), ("ALBUM_ARTIST", "Various")];
        assert_eq!(artist_and_album(&tags), (Some("Various"), None));
        assert_eq!(artist_and_album(&[("title", "Test Tone")]), (None, None));
    }

    #[test]
    fn parses_chapters() {
        let list = MpvNode::Array(vec![
            map(vec![("title", MpvNode::String("Intro".into())), ("time", MpvNode::Double(0.0))]),
            map(vec![("time", MpvNode::Int(60))]),
        ]);
        let c = parse_chapters(&list);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].title, "Intro");
        assert_eq!(c[1].start, 60.0);
    }

    #[test]
    fn subtitle_pos_lifts_by_the_inset() {
        assert_eq!(subtitle_pos_for_inset(None, 1080), 100);
        assert_eq!(subtitle_pos_for_inset(Some(0), 1080), 100);
        assert_eq!(subtitle_pos_for_inset(Some(30), 1080), 100);
        // 150 px - 33 px default margin = 117 px of 1080 = 10.8 % -> 11 %
        assert_eq!(subtitle_pos_for_inset(Some(150), 1080), 89);
        assert_eq!(subtitle_pos_for_inset(Some(100), 0), 100);
        assert_eq!(subtitle_pos_for_inset(Some(5000), 720), 0);
    }

    #[test]
    fn aid_values() {
        assert_eq!(track_id(&MpvNode::String("no".into())), None);
        assert_eq!(track_id(&MpvNode::String("3".into())), Some(3));
        assert_eq!(track_id(&MpvNode::None), None);
    }

    #[test]
    fn clearer_dialogue_downmix_requires_a_multichannel_source_and_stereo_output() {
        assert_eq!(dialogue_filter(false, Some(6), Some(2)), None);
        for (source, output) in [(None, None), (Some(1), Some(2)), (Some(2), Some(2)), (Some(6), Some(6)), (Some(6), None)] {
            assert_eq!(dialogue_filter(true, source, output), Some(DIALOGUE_COMPRESSOR));
        }
        assert_eq!(dialogue_filter(true, Some(6), Some(2)), Some(DIALOGUE_STEREO_DOWNMIX));
    }
}
