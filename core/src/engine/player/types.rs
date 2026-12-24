//! The public types of the player: configuration, state, media info and the listener traits.

use super::*;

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
    /// Cache directory for derived files such as converted pictures (`cache_dir/images`).
    /// Defaults to `data_dir`.
    pub cache_dir: PathBuf,
    /// Thresholds for resuming a stored position.
    pub resume_rules: ResumeRules,
    /// Draw through libmpv's render API instead of a native window (`vo=libmpv`, no `wid`). The
    /// host then calls [`Player::attach_gl_renderer`] and [`Player::render_frame`]. Needed on
    /// macOS, where mpv ignores `wid`. Off by default; `wid` is ignored when this is on.
    pub render_api: bool,
    /// How Blender is looked for when a `.blend` file opens. `None` looks for the one installed on
    /// this system; a test gives its own.
    pub blender: Option<crate::model3d::BlenderLookup>,
}

impl PlayerConfig {
    pub fn new(libmpv_path: PathBuf, data_dir: PathBuf) -> PlayerConfig {
        PlayerConfig {
            libmpv_path,
            wid: None,
            mpv_options: Vec::new(),
            settings: Settings::default(),
            cache_dir: data_dir.clone(),
            data_dir,
            resume_rules: ResumeRules::default(),
            render_api: false,
            blender: None,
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
    /// The audio output is carrying an encoded S/PDIF bitstream.
    pub audio_passthrough: bool,
    /// An address has a finite timeline and supports seeking beyond the stream cache.
    pub address_seekable: bool,
    /// A finite, non-adaptive address for which a preview can be generated.
    pub address_preview: bool,
    pub audio_track: Option<i64>,
    pub subtitle_track: Option<i64>,
    pub secondary_subtitle_track: Option<i64>,
    pub eof_reached: bool,
    pub buffering: bool,
    /// Absolute time (seconds) up to which the demuxer has the file buffered. Changes smaller than
    /// half a second are not reported, so a UI is not woken up for every packet read.
    pub buffered: f64,
    /// Whether an image slideshow is currently running.
    pub slideshow: bool,
    /// The clip of a motion photo is playing in place of the picture. Nothing else of the state
    /// (position, pause, end, tracks) tells of it.
    pub motion: bool,
}

impl PlaybackState {
    /// A slideshow runs or the clip of a motion photo plays: what the host's sleep guard takes as
    /// `slideshow` for a picture, which keeps the display on as a video does.
    pub fn picture_in_motion(&self) -> bool {
        self.slideshow || self.motion
    }
}

/// A chapter of the current file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub title: String,
    pub start: f64,
}

/// Image-specific facts about a loaded image file (`None` for video and audio).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageDetails {
    pub format: Option<crate::image::ImageFormat>,
    pub animated: bool,
    pub frame_count: Option<u32>,
    pub loop_count: Option<u32>,
    /// True when core converted the source file into a cached PNG or JPEG before handing it to mpv.
    pub converted: bool,
    /// The picture has a clip that [`Player::play_motion`] can show (a motion photo or a Live Photo).
    pub motion: bool,
    /// The photo has a gain map: on a screen that shows HDR (`Player::set_hdr_screen`) it is shown
    /// in HDR, in place of the picture that was on screen first.
    pub hdr: bool,
}

/// Facts about a loaded 3D model (`None` in [`MediaInfo::model`] for everything else).
#[derive(Debug, Clone, PartialEq)]
pub struct ModelDetails {
    pub format: crate::model3d::ModelFormat,
    pub triangles: u64,
    pub vertices: u64,
    /// Points of a cloud (0 for a mesh).
    pub points: u64,
    /// Ranges of the index buffer drawn with one material.
    pub parts: u32,
    /// Texture images the model names (not decoded yet when the file opens).
    pub textures: u32,
    /// Size of the file in bytes (0 when it could not be read).
    pub file_size: u64,
    /// What did not stop the file from opening: a missing texture, an ignored extension, skipped parts.
    pub warnings: Vec<crate::model3d::Warning>,
}

impl ModelDetails {
    pub(crate) fn of(scene: &crate::model3d::Scene, file_size: u64) -> Self {
        Self {
            format: scene.format,
            triangles: scene.triangle_count() as u64,
            vertices: scene.vertex_count() as u64,
            points: scene.point_count() as u64,
            parts: u32::try_from(scene.parts.len()).unwrap_or(u32::MAX),
            textures: u32::try_from(scene.textures.len()).unwrap_or(u32::MAX),
            file_size,
            warnings: scene.warnings.clone(),
        }
    }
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
    /// Display size before rotation: the encoded height, and the encoded width scaled by the pixel
    /// aspect ratio (720x576 PAR 64/45 gives 1024x576). 0 when the file has no video.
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
    /// Image-specific facts when `kind` is [`MediaKind::Image`], `None` for video and audio.
    pub image: Option<ImageDetails>,
    /// Model-specific facts when `kind` is [`MediaKind::Model`], `None` for everything else.
    pub model: Option<ModelDetails>,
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
    pub(super) fn flags(self) -> &'static str {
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
    /// Draws `still` and writes it to `path` as a PNG; whether a complete file is there. Called by
    /// [`Player::screenshot`] on its caller's thread, never the GL thread: the host draws on the GL
    /// thread with [`Player::render_still`] and waits for it, encodes on the calling thread, and stops
    /// waiting when the renderer is detached. The picture on screen must not change.
    fn save_still(&self, _still: Still, _path: String) -> bool {
        false
    }
}

/// Receives player events. Methods run on the player's event thread: keep them short and
/// marshal to the UI thread. A panic inside a method is caught and logged.
pub trait PlayerListener: Send + Sync {
    fn on_state_changed(&self, state: PlaybackState);
    fn on_file_loaded(&self, info: MediaInfo);
    fn on_end_of_file(&self, reason: EndReason);
    fn on_error(&self, message: String);
    /// A network source failed. Hosts may show a network-specific error.
    fn on_address_error(&self, message: String) {
        self.on_error(message);
    }
    /// A file of a selection could not be opened and the next one is on its way in its place, so
    /// [`on_error`](Self::on_error) and [`on_end_of_file`](Self::on_end_of_file) are not called for it:
    /// playback goes on. The app says that a file could not be opened. Told on the thread that asked for
    /// the step when the file was refused before it started. Optional.
    fn on_file_skipped(&self, _message: String) {}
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
    /// The `.cube` file remembered for the file that just loaded cannot be used (it is gone or not a
    /// valid table), so the file plays without log colours: the file's name and the reason, in
    /// English. The choice stays remembered. Optional.
    fn on_log_colors_unavailable(&self, _file: String, _reason: String) {}
    /// The picture on screen was swapped for its HDR rendering (`true`: it is BT.2020 PQ now) or
    /// for the photo's own picture again (`false`: the screen is not HDR any more), without a new
    /// file loading. A host that picks its own HDR output reads the colours of the picture then.
    /// Loading another file is no such change: it starts as the photo's own picture. Optional.
    fn on_hdr_picture_changed(&self, _shown: bool) {}
    /// The turn of a JPEG, HEIC or TIFF photo was written to its file (`true`: the file says it
    /// now, the view stays as it is and nothing loads again) or could not be (`false`: the file is
    /// read-only, changed on disk or not safe to change; the view stays turned). Also told for a
    /// photo that was left, or when the player ends. Never called for other formats, which turn on
    /// the view only. Optional.
    fn on_picture_rotation_saved(&self, _written: bool) {}
    /// The photo editor has read the picture: the histogram and the automatic values can be asked
    /// for. An error means the picture cannot be read, so it cannot be saved either. Once for each
    /// session. Optional.
    fn on_edit_ready(&self, _result: std::result::Result<(), crate::image::save::EditError>) {}
    /// A save of the photo editor ended ([`Player::edit_save`]): the file written, or why not.
    /// Optional.
    fn on_edit_saved(
        &self,
        _result: std::result::Result<crate::image::save::Saved, crate::image::save::EditError>,
    ) {
    }
    /// The photo editor closed without [`Player::edit_end`]: another file was opened, or the file
    /// changed on disk. Optional.
    fn on_edit_ended(&self, _reason: super::EditEnd) {}
    /// A Blender file that opens in the background has started to be prepared (`true`) or is no longer
    /// (`false`: it opened, failed, or another file was opened first). The file that was open stays open
    /// and plays meanwhile; the app says that the new one is being prepared. Optional.
    /// Called while a lock of the player is held: it must not call back into the player.
    fn on_file_preparing(&self, _preparing: bool) {}
    /// A 3D model that was being prepared in the background cannot be opened (see
    /// [`on_file_preparing`](Self::on_file_preparing)): nothing changed, the file that was open stays open.
    /// `feature` names what the model needs that is not supported, or is `None` for a damaged file.
    /// Optional. Called while a lock of the player may be held: it must not call back into the player.
    fn on_model_refused(&self, _feature: Option<String>) {}
}
