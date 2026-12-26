//! High-level player: owns an `Mpv`, an event thread, playback state, track choice,
//! resume positions and the folder playlist.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::engine::mpv::{
    EndFileReason, GlRenderCallbacks, GlRenderContext, Mpv, MpvEvent, MpvFormat, MpvLib, MpvNode,
};
use crate::error::{CoreError, Result};
pub use crate::image::ImageViewState;
use crate::image::meta;
use crate::image::motion::{MotionSource, find_motion};
use crate::library::playlist::{FolderPlaylist, Repeat};
use crate::library::resume::{
    AUDIO_MIN_RESUME_DURATION, FilePrefs, ResumeRules, ResumeStore, SubtitleTrackChoice,
};
use crate::media::address;
use crate::media::address::source_key;
use crate::media::formats::MediaKind;
use crate::media::profile::{MediaProfile, ResumePolicy};
pub use crate::media::tracks::{Track, TrackKind};
use crate::media::tracks::{TrackChoice, TrackPrefs, choose_tracks_with_file_prefs};
use crate::media::volume_fade::VolumeFade;
use crate::model3d::ModelLayers;
use crate::settings::Settings;
use crate::video360::gopro::open as gopro_open;
use crate::video360::horizon::UpTrack;
use crate::video360::insta360::open as insta360_open;
use crate::video360::insta360::speed::{Sample, Verdict, Window};
use crate::video360::projection::{
    self, Projection, ProjectionKind, ProjectionOverride, Rotation, level_rotation,
};
use crate::video360::view360::ViewState;
use crate::video360::view360::{self, FORCED_OPTIONS, shader_opts};
pub use device_watch::{DeviceStep, DeviceWatch};
pub use edit::{EditEnd, EditSave, EditStart, EditState};
pub use host_subtitles::{HostSubtitleLine, HostSubtitles};
use host_subtitles::{Shows, SubtitleShow};
pub use model_view::{AUTO_ROTATE_DEG_PER_SEC, ModelView, ModelViewState};
use options::{bitstream_output, spdif_codecs};
pub use statistics::PlaybackStatistics;
pub use still::Still;
pub use subtitle_style::subtitle_pos_for_inset;
use subtitles::SECONDARY_SCALE;
pub use subtitles::{SECONDARY_SUBTITLE_MAX_POSITION, SECONDARY_SUBTITLE_POSITION};
pub use transport::{
    VOLUME_MAX, VOLUME_NORMAL, VolumeChange, check_open, check_open_files, mute_locked,
    step_volume, volume_change, volume_limit, volume_locked, volume_unmutes,
};

const HOOK_PRELOADED: &str = "on_preloaded";
const HOOK_ID: u64 = 1000;
/// Longest the `on_preloaded` hook waits for the projection detection of a file (normally done long before).
const DETECT_TIMEOUT: Duration = Duration::from_secs(3);

/// Seconds between periodic resume saves while playing.
const SAVE_INTERVAL: Duration = Duration::from_secs(15);
/// How long a just-applied resume seek protects the stored position from being overwritten.
const RESUME_GUARD: Duration = Duration::from_secs(3);

mod bitstream;
mod blend_open;
mod clip_steps;
mod device_watch;
mod dialogue;
mod edit;
mod events;
mod give_way;
mod hand_over;
mod hdr;
mod host_subtitles;
mod image_info;
mod image_view;
mod level;
mod load;
mod log_colors;
mod look_motion;
mod media_info;
mod mirror;
mod model_view;
mod motion;
mod options;
mod refine;
mod render;
mod rotation_save;
mod shader_lists;
mod speed_watch;
mod state;
mod statistics;
mod still;
mod subtitle_style;
mod subtitles;
mod transport;
mod types;
mod view;

use dialogue::*;
use level::*;
use log_colors::LogApplied;
pub(crate) use media_info::*;
use speed_watch::*;
use state::*;
use subtitle_style::*;
pub use types::*;

use crate::common::util::lock;

fn guarded<F: FnOnce()>(what: &str, f: F) {
    if catch_unwind(AssertUnwindSafe(f)).is_err() {
        log::error!("listener panicked in {what}");
    }
}

/// The player. Create with [`Player::new`]; always call [`Player::shutdown`] (also done on drop).
pub struct Player {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
    view_thread: Mutex<Option<JoinHandle<()>>>,
    thread_id: ThreadId,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn check_finite(v: f64) -> Result<()> {
    if v.is_finite() {
        Ok(())
    } else {
        Err(CoreError::InvalidArgument(format!(
            "not a finite number: {v}"
        )))
    }
}

fn path_str(p: &Path) -> Result<&str> {
    p.to_str().ok_or_else(|| {
        CoreError::InvalidArgument(format!("path is not valid UTF-8: {}", p.display()))
    })
}

/// Effective clockwise rotation: the file's own metadata plus the user's override.
pub(crate) fn combined_rotation(source: u32, user: u32) -> u32 {
    (source + user) % 360
}

/// mpv's `hwdec` for the user's hardware decoding setting.
fn hwdec_value(on: bool) -> &'static str {
    if on { "auto-safe" } else { "no" }
}

/// Seconds on a clock that only moves forward.
fn monotonic_seconds() -> f64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// What a worker reads from a file while it loads: its spherical metadata and, for a picture, the
/// clip of a motion photo and the gain map of an HDR one. One read of the picture's metadata serves
/// all.
#[derive(Default)]
pub(super) struct Detection {
    pub(super) projection: Option<Projection>,
    pub(super) motion: Option<MotionSource>,
    pub(super) gain_map: Option<crate::image::hdr::GainMapSource>,
}

fn detect_file(path: &Path) -> Detection {
    if !crate::image::motion::applies_to(path) {
        return Detection {
            projection: projection::detect(path),
            motion: None,
            gain_map: None,
        };
    }
    let meta = meta::read(path);
    Detection {
        projection: projection::detect_with_meta(path, &meta),
        motion: find_motion(path, &meta),
        gain_map: crate::image::hdr::find_gain_map(path, &meta),
    }
}

fn spawn_detection(path: &Path) -> Option<Receiver<Detection>> {
    if !projection::applies_to(path) && !crate::image::motion::applies_to(path) {
        return None;
    }
    let (tx, rx) = channel();
    let p = path.to_path_buf();
    std::thread::Builder::new()
        .name("lanterna-detect".into())
        .spawn(move || {
            let _ = tx.send(catch_unwind(|| detect_file(&p)).unwrap_or_default());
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

impl Player {
    pub fn new(config: PlayerConfig, listener: Arc<dyn PlayerListener>) -> Result<Arc<Player>> {
        let lib = MpvLib::load(&config.libmpv_path)?;
        std::fs::create_dir_all(&config.data_dir)?;
        // mpv does not create the shader cache directory itself; without it
        // nothing is cached and warm starts lose ~190 ms.
        let shader_cache = config.data_dir.join("shader-cache");
        std::fs::create_dir_all(&shader_cache)?;
        let shader_path = view360::install_shader_or_path(&config.data_dir);
        edit::sweep(&config.cache_dir);
        let opt = |k: &str, v: &str| (k.to_string(), v.to_string());
        let mut options = vec![
            opt("vo", "gpu-next"),
            opt("audio-display", "no"),
            opt("ytdl", "no"),
            opt("tls-verify", "yes"),
            opt("network-timeout", address::NETWORK_TIMEOUT_SECONDS),
            opt(
                "audio-spdif",
                spdif_codecs(config.settings.audio_passthrough),
            ),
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
            opt(
                "sub-scale",
                &config.settings.subtitle_scale.scale().to_string(),
            ),
            opt(
                "audio-device",
                config.settings.audio_device.as_deref().unwrap_or("auto"),
            ),
            opt("gpu-shader-cache-dir", &shader_cache.to_string_lossy()),
            opt("volume", &config.settings.volume.to_string()),
            opt("terminal", "no"),
            opt("screenshot-png-compression", still::PNG_COMPRESSION),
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
        log::debug!(
            "audio passthrough setting: {}",
            config.settings.audio_passthrough
        );
        // mpv's own subtitle border style, restored when the dark background is turned off again.
        let sub_style = SubStyle {
            border: mpv
                .get_property_string("sub-border-style")
                .unwrap_or_else(|_| "outline-and-shadow".into()),
            back: mpv.get_property_string("sub-back-color").ok(),
        };
        if config.settings.subtitle_background {
            sub_style.apply(&mpv, true)?;
        }
        let dialogue_filter = dialogue_filter(
            config.settings.clearer_dialogue && !config.settings.audio_passthrough,
            None,
            None,
        );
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
            ("secondary-sid", MpvFormat::String),
            ("eof-reached", MpvFormat::Flag),
            ("paused-for-cache", MpvFormat::Flag),
            ("path", MpvFormat::String),
            ("demuxer-cache-time", MpvFormat::Double),
            ("track-list", MpvFormat::Node),
            (AUDIO_SOURCE_CHANNELS, MpvFormat::Int64),
            // A new device can negotiate the same channel count as the previous device.
            (AUDIO_OUTPUT_CHANNELS, MpvFormat::None),
            ("audio-out-params/format", MpvFormat::String),
            ("osd-dimensions", MpvFormat::Node),
            ("video-params", MpvFormat::Node),
            // The range and depth of the picture, for the log colour conversion.
            ("video-params/colorlevels", MpvFormat::String),
            ("video-params/pixelformat", MpvFormat::String),
            ("video-params/hw-pixelformat", MpvFormat::String),
        ];
        for (i, (name, fmt)) in observed.iter().enumerate() {
            mpv.observe(name, *fmt, i as u64 + 1)?;
        }
        // Track choice runs inside this hook, before decoders are created.
        mpv.hook_add(HOOK_PRELOADED, HOOK_ID)?;
        if let Err(e) = mpv.request_log_messages("warn") {
            log::debug!("cannot request mpv log messages: {e}");
        }

        let volume = config.settings.volume;
        let state = PlaybackState {
            volume: f64::from(volume),
            speed: 1.0,
            ..PlaybackState::default()
        };
        let level = config.settings.level_horizon;
        let slideshow_interval = config.settings.slideshow_interval();
        let shared = Arc::new(Shared {
            render: Mutex::new(None),
            render_host: Mutex::new(None),
            render_api: config.render_api,
            surface: Mutex::new(None),
            mpv,
            listener,
            settings: Mutex::new(config.settings),
            rules: config.resume_rules,
            volume: Mutex::new(VolumeFade::new(f64::from(volume))),
            state: Mutex::new(state),
            subtitle_bottom: AtomicI64::new(-1),
            subtitle_show: Mutex::new(SubtitleShow::default()),
            bitstream_declined: AtomicBool::new(false),
            output_is_bitstream: AtomicBool::new(false),
            file: Mutex::new(FileCtx::default()),
            resume: Mutex::new(ResumeStore::load(&config.data_dir)),
            dialogue_filter: Mutex::new(dialogue_filter),
            sub_style,
            wake: Arc::new(Mutex::new(false)),
            wake_cv: Arc::new(Condvar::new()),
            stop: AtomicBool::new(false),
            model: Mutex::new(None),
            model_epoch: AtomicU64::new(0),
            model_dragging: AtomicBool::new(false),
            model_layers: Mutex::new(ModelLayers::ALL),
            waiting: AtomicBool::new(false),
            hand_over: Mutex::default(),
            v360: Mutex::new(V360 {
                override_: None,
                detected: None,
                picture: false,
                redraws: 0,
                projection: Projection::flat(),
                view: ViewState::default(),
                active: false,
                saved: Vec::new(),
                level,
                track: None,
                dynamic: None,
            }),
            look: Mutex::default(),
            v360_apply: Mutex::new(()),
            still_options: Mutex::default(),
            still_drawn: AtomicBool::new(false),
            shader_path,
            view_dirty: Mutex::new(false),
            view_cv: Condvar::new(),
            projection_notice: Mutex::new(None),
            level_loader: Mutex::new(None),
            image_view: Mutex::new(image_view::ImageViewCtrl::default()),
            slideshow: Mutex::new(crate::image::Slideshow::new(slideshow_interval)),
            sharper: Mutex::default(),
            prefetch: Mutex::default(),
            hdr: Mutex::default(),
            rotation: Arc::default(),
            state_dirty: AtomicBool::new(false),
            position_pace: Mutex::default(),
            data_dir: config.data_dir.clone(),
            cache_dir: config.cache_dir.clone(),
            log: Mutex::new(LogApplied::default()),
            rows_flipped: Mutex::default(),
            turn: Mutex::default(),
            edit: Mutex::default(),
            edit_installed: Mutex::default(),
            shader_list: Mutex::new(()),
            me: std::sync::OnceLock::new(),
            blender: config.blender,
            blend_job: Mutex::new(None),
            blend_carry: Mutex::new(None),
        });
        let _ = shared.me.set(Arc::downgrade(&shared));

        // The callback holds only the wake flag and its condition variable, never the player
        // state: libmpv can run it on its own thread at the very moment the last reference to the
        // state is released, and dropping the state (and with it the mpv handle) from inside that
        // callback would deadlock on libmpv's own wakeup lock.
        let (wake, wake_cv) = (Arc::clone(&shared.wake), Arc::clone(&shared.wake_cv));
        shared.mpv.set_wakeup_callback(Box::new(move || {
            *lock(&wake) = true;
            wake_cv.notify_one();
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

    /// The files of what is open and the `ffmpeg` stream of the sound track being heard, as
    /// [`crate::convert::Session::set_open_file`] takes them; `None` when nothing is open. A split
    /// recording has every part, anything else one file. The stream is `None` when no track is
    /// heard, or one that comes from another file.
    pub fn heard_audio(&self) -> Option<(Vec<PathBuf>, Option<i64>)> {
        let shared = self.alive().ok()?;
        let path = PathBuf::from(lock(&shared.state).path.clone()?);
        let mut paths = lock(&shared.file).joined_parts.clone();
        // Else what was joined before is not what is open now.
        if !paths.contains(&path) {
            paths = vec![path];
        }
        let tracks = shared.mpv.get_property_node("track-list").ok()?;
        let flag = |track: &MpvNode, key| track.get(key).and_then(MpvNode::as_bool) == Some(true);
        let stream = tracks
            .as_array()
            .unwrap_or_default()
            .iter()
            .find(|track| {
                track.get("type").and_then(MpvNode::as_str) == Some("audio")
                    && flag(track, "selected")
            })
            .filter(|track| !flag(track, "external"))
            .and_then(|track| track.get("ff-index").and_then(MpvNode::as_i64));
        Some((paths, stream))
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
    pub fn simulate_level_track(&self, track: crate::video360::horizon::UpTrack) {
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

    /// Saves the position and stops the event thread. Safe to call more than once. A renderer the
    /// host forgot to detach is freed here (without a current GL context, so call
    /// [`Player::detach_renderer`] first); no host callback runs after this returns.
    pub fn shutdown(&self) {
        // The turns of photos not saved yet are written before the player ends.
        self.shared.rotation_drain();
        self.shared.edit_drain();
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

#[cfg(test)]
mod tests;
