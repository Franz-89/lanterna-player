//! Swift bridge for `lanterna-core`, generated with UniFFI (proc-macro style, no UDL).
//!
//! The types below are *mirror types*: plain copies of the core's data with `From` conversions
//! in both directions, so the core stays free of UniFFI. Paths cross the boundary as `String`.
//!
//! Swift-facing API (names are the Swift names):
//!
//! - Records and enums: `PlaybackState`, `MediaInfo`, `MediaKind`, `Track`, `TrackKind`, `Chapter`, `EndReason`,
//!   `SeekPrecision`, `Settings`, `SubtitleMode`, `WindowSize`, `WindowGeometry`, `Dirs`, `MpvOption`, and for 360
//!   video `Projection`, `ProjectionKind`, `StereoLayout`, `ProjectionSource`, `ProjectionOverride`,
//!   `ViewState`, and for two-lens cameras `DualFisheye`, `FisheyeLens`.
//! - Error: `LanternaError` (thrown by every fallible call).
//! - Object `Player`: `Player(libmpvPath:dataDir:renderApi:mpvOptions:settings:listener:)` plus every
//!   core command (`open`, `togglePause`, `seekAbsolute`, ..., `shutdown`) and the render methods
//!   (`attachGlRenderer`, `renderFrame`, `reportSwap`, `detachRenderer`).
//! - Object `ThumbnailGenerator`: `ThumbnailGenerator(libmpvPath:cacheDir:)`, `thumbnailAt(path:secs:)`, `coverArt(path:)`.
//! - Callback interfaces implemented in Swift: `PlayerListener` and `RenderHost`.
//! - Free functions: `loadSettings(dir:language:)`, `saveSettings(settings:dir:)`, `defaultDirs()`, `osLanguage()`,
//!   `initialView(projection:)`, `videoExtensions()`, `audioExtensions()`, `mediaKindOfPath(path:)`,
//!   `isMediaFile(path:)`, `insta360TwinOf(path:)`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use lanterna_core as lc;

pub use cast::*;

pub mod cast;
mod speech;
mod speech_ctl;
mod strings;

pub use speech_ctl::*;

uniffi::setup_scaffolding!();

// ---------------------------------------------------------------- errors

/// Every failure the core can report.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum LanternaError {
    #[error("cannot load libmpv: {message}")]
    LibraryLoad { message: String },
    #[error("mpv error {code}: {message}")]
    Mpv { code: i32, message: String },
    #[error("i/o error: {message}")]
    Io { message: String },
    #[error("settings error: {message}")]
    Settings { message: String },
    #[error("invalid argument: {message}")]
    InvalidArgument { message: String },
    #[error("unsupported: {message}")]
    Unsupported { message: String },
    #[error("request cancelled")]
    Cancelled,
    #[error("already shut down")]
    Shutdown,
}

impl From<lc::CoreError> for LanternaError {
    fn from(e: lc::CoreError) -> Self {
        use lc::CoreError as C;
        match e {
            C::LibraryLoad(message) => LanternaError::LibraryLoad { message },
            C::Mpv { code, message } => LanternaError::Mpv { code, message },
            C::Io(message) => LanternaError::Io { message },
            C::Settings(message) => LanternaError::Settings { message },
            C::InvalidArgument(message) => LanternaError::InvalidArgument { message },
            C::Unsupported(message) => LanternaError::Unsupported { message },
            C::Cancelled => LanternaError::Cancelled,
            C::Shutdown => LanternaError::Shutdown,
        }
    }
}

type Res<T> = Result<T, LanternaError>;

// ---------------------------------------------------------------- data mirrors

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TrackKind {
    Video,
    Audio,
    Subtitle,
}

impl From<lc::TrackKind> for TrackKind {
    fn from(k: lc::TrackKind) -> Self {
        match k {
            lc::TrackKind::Video => TrackKind::Video,
            lc::TrackKind::Audio => TrackKind::Audio,
            lc::TrackKind::Subtitle => TrackKind::Subtitle,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Track {
    pub id: i64,
    pub kind: TrackKind,
    pub title: Option<String>,
    pub lang: Option<String>,
    pub codec: Option<String>,
    pub default: bool,
    pub forced: bool,
    pub external: bool,
    /// The video track is an attached cover image.
    pub albumart: bool,
}

impl From<lc::Track> for Track {
    fn from(t: lc::Track) -> Self {
        Track {
            id: t.id,
            kind: t.kind.into(),
            title: t.title,
            lang: t.lang,
            codec: t.codec,
            default: t.default,
            forced: t.forced,
            external: t.external,
            albumart: t.albumart,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Chapter {
    pub title: String,
    pub start: f64,
}

impl From<lc::Chapter> for Chapter {
    fn from(c: lc::Chapter) -> Self {
        Chapter { title: c.title, start: c.start }
    }
}

// ---------------------------------------------------------------- 360 video
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ProjectionKind {
    Flat,
    Equirectangular,
    Cubemap,
    Mesh,
    DualFisheye,
}

impl From<lc::ProjectionKind> for ProjectionKind {
    fn from(k: lc::ProjectionKind) -> Self {
        match k {
            lc::ProjectionKind::Flat => ProjectionKind::Flat,
            lc::ProjectionKind::Equirectangular => ProjectionKind::Equirectangular,
            lc::ProjectionKind::Cubemap => ProjectionKind::Cubemap,
            lc::ProjectionKind::Mesh => ProjectionKind::Mesh,
            lc::ProjectionKind::DualFisheye => ProjectionKind::DualFisheye,
        }
    }
}

impl From<ProjectionKind> for lc::ProjectionKind {
    fn from(k: ProjectionKind) -> Self {
        match k {
            ProjectionKind::Flat => lc::ProjectionKind::Flat,
            ProjectionKind::Equirectangular => lc::ProjectionKind::Equirectangular,
            ProjectionKind::Cubemap => lc::ProjectionKind::Cubemap,
            ProjectionKind::Mesh => lc::ProjectionKind::Mesh,
            ProjectionKind::DualFisheye => lc::ProjectionKind::DualFisheye,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StereoLayout {
    Mono,
    TopBottom,
    LeftRight,
}

impl From<lc::StereoLayout> for StereoLayout {
    fn from(l: lc::StereoLayout) -> Self {
        match l {
            lc::StereoLayout::Mono => StereoLayout::Mono,
            lc::StereoLayout::TopBottom => StereoLayout::TopBottom,
            lc::StereoLayout::LeftRight => StereoLayout::LeftRight,
        }
    }
}

impl From<StereoLayout> for lc::StereoLayout {
    fn from(l: StereoLayout) -> Self {
        match l {
            StereoLayout::Mono => lc::StereoLayout::Mono,
            StereoLayout::TopBottom => lc::StereoLayout::TopBottom,
            StereoLayout::LeftRight => lc::StereoLayout::LeftRight,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ProjectionSource {
    None,
    Metadata,
    Override,
}

impl From<lc::ProjectionSource> for ProjectionSource {
    fn from(s: lc::ProjectionSource) -> Self {
        match s {
            lc::ProjectionSource::None => ProjectionSource::None,
            lc::ProjectionSource::Metadata => ProjectionSource::Metadata,
            lc::ProjectionSource::Override => ProjectionSource::Override,
        }
    }
}

impl From<ProjectionSource> for lc::ProjectionSource {
    fn from(s: ProjectionSource) -> Self {
        match s {
            ProjectionSource::None => lc::ProjectionSource::None,
            ProjectionSource::Metadata => lc::ProjectionSource::Metadata,
            ProjectionSource::Override => lc::ProjectionSource::Override,
        }
    }
}

/// Projection of the current video. Angles are degrees.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Projection {
    pub kind: ProjectionKind,
    pub stereo: StereoLayout,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub coverage_h: f64,
    pub coverage_v: f64,
    pub source: ProjectionSource,
    /// Lens geometry of a `DualFisheye` picture (an Insta360 or DJI two-lens file), `None` for every other kind.
    pub lenses: Option<DualFisheye>,
}

/// One fisheye lens of a dual-fisheye frame (see `core/src/video360/projection.rs`): positions are normalised
/// over the whole side-by-side frame, angles are degrees.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FisheyeLens {
    pub u: f64,
    pub v: f64,
    pub radius: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub half_fov: f64,
    /// Distortion polynomial `k1 ..= k5` (all zero is the plain equidistant lens).
    pub k: Vec<f64>,
}

/// Geometry of a dual-fisheye frame: `first` is the left half (looks forward), `second` the right half.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DualFisheye {
    pub first: FisheyeLens,
    pub second: FisheyeLens,
    /// The turn from the levelled world to the camera, row-major (9 numbers), when the file has usable
    /// motion data; `None` otherwise.
    pub level: Option<Vec<f64>>,
}

impl From<lc::FisheyeLens> for FisheyeLens {
    fn from(l: lc::FisheyeLens) -> Self {
        FisheyeLens { u: l.u, v: l.v, radius: l.radius, yaw: l.yaw, pitch: l.pitch, roll: l.roll, half_fov: l.half_fov, k: l.k.to_vec() }
    }
}

impl From<FisheyeLens> for lc::FisheyeLens {
    fn from(l: FisheyeLens) -> Self {
        let mut k = [0.0; 5];
        for (slot, v) in k.iter_mut().zip(&l.k) {
            *slot = *v;
        }
        lc::FisheyeLens { u: l.u, v: l.v, radius: l.radius, yaw: l.yaw, pitch: l.pitch, roll: l.roll, half_fov: l.half_fov, k }
    }
}

impl From<lc::DualFisheye> for DualFisheye {
    fn from(d: lc::DualFisheye) -> Self {
        DualFisheye {
            first: d.lenses[0].into(),
            second: d.lenses[1].into(),
            level: d.level.map(|m| m.iter().flatten().copied().collect()),
        }
    }
}

impl From<DualFisheye> for lc::DualFisheye {
    fn from(d: DualFisheye) -> Self {
        let level = d.level.filter(|m| m.len() == 9).map(|m| [[m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], m[8]]]);
        lc::DualFisheye { lenses: [d.first.into(), d.second.into()], level }
    }
}

impl From<lc::Projection> for Projection {
    fn from(p: lc::Projection) -> Self {
        Projection {
            kind: p.kind.into(),
            stereo: p.stereo.into(),
            yaw: p.yaw,
            pitch: p.pitch,
            roll: p.roll,
            coverage_h: p.coverage_h,
            coverage_v: p.coverage_v,
            source: p.source.into(),
            lenses: p.lenses.map(Into::into),
        }
    }
}

impl From<Projection> for lc::Projection {
    fn from(p: Projection) -> Self {
        lc::Projection {
            kind: p.kind.into(),
            stereo: p.stereo.into(),
            yaw: p.yaw,
            pitch: p.pitch,
            roll: p.roll,
            coverage_h: p.coverage_h,
            coverage_v: p.coverage_v,
            source: p.source.into(),
            lenses: p.lenses.map(Into::into),
        }
    }
}

/// A manual 360 choice for the current file (`None` in `set_projection` follows the file).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ProjectionOverride {
    Flat,
    Equirectangular { stereo: StereoLayout },
    Equirectangular180 { stereo: StereoLayout },
}

impl From<ProjectionOverride> for lc::ProjectionOverride {
    fn from(o: ProjectionOverride) -> Self {
        match o {
            ProjectionOverride::Flat => lc::ProjectionOverride::Flat,
            ProjectionOverride::Equirectangular { stereo } => lc::ProjectionOverride::Equirectangular { stereo: stereo.into() },
            ProjectionOverride::Equirectangular180 { stereo } => {
                lc::ProjectionOverride::Equirectangular180 { stereo: stereo.into() }
            }
        }
    }
}

/// Where the 360 view is looking. Degrees; `fov` is the horizontal field of view (30 to 120).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct ViewState {
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub fov: f64,
}

impl From<lc::ViewState> for ViewState {
    fn from(v: lc::ViewState) -> Self {
        ViewState { yaw: v.yaw, pitch: v.pitch, roll: v.roll, fov: v.fov }
    }
}

/// Kind of a media file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MediaKind {
    Video,
    Audio,
}

impl From<lc::MediaKind> for MediaKind {
    fn from(k: lc::MediaKind) -> Self {
        match k {
            lc::MediaKind::Video => MediaKind::Video,
            lc::MediaKind::Audio => MediaKind::Audio,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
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
    pub tracks: Vec<Track>,
    pub chapters: Vec<Chapter>,
    /// Stored position (seconds) playback is resuming from, if any.
    pub resume_position: Option<f64>,
    /// How the picture maps onto the world (`Flat` for an ordinary video).
    pub projection: Projection,
    /// An Insta360 pair whose other lens file is missing or cannot be used: half of the 360 view is black.
    pub insta360_missing_twin: bool,
    /// A two-track Insta360 file whose second track cannot be used: half of the 360 view is black.
    pub insta360_missing_lens: bool,
    /// The file plays as its low-resolution LRV preview because the original is too slow on this Mac.
    pub insta360_preview: bool,
    /// Clockwise rotation the picture is shown with (the file's metadata plus the user's own): 0, 90, 180 or 270.
    /// At 90 or 270 the picture is as wide as `video_height` and as tall as `video_width`.
    pub video_rotation: u32,
}

impl From<lc::MediaInfo> for MediaInfo {
    fn from(m: lc::MediaInfo) -> Self {
        MediaInfo {
            path: m.path,
            duration: m.duration,
            title: m.title,
            kind: m.kind.into(),
            artist: m.artist,
            album: m.album,
            video_width: m.video_width,
            video_height: m.video_height,
            tracks: m.tracks.into_iter().map(Into::into).collect(),
            chapters: m.chapters.into_iter().map(Into::into).collect(),
            resume_position: m.resume_position,
            projection: m.projection.into(),
            insta360_missing_twin: m.insta360_missing_twin,
            insta360_missing_lens: m.insta360_missing_lens,
            insta360_preview: m.insta360_preview,
            video_rotation: m.video_rotation,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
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
    pub buffered: f64,
}

impl From<lc::PlaybackState> for PlaybackState {
    fn from(s: lc::PlaybackState) -> Self {
        PlaybackState {
            path: s.path,
            position: s.position,
            duration: s.duration,
            paused: s.paused,
            volume: s.volume,
            muted: s.muted,
            speed: s.speed,
            audio_track: s.audio_track,
            subtitle_track: s.subtitle_track,
            eof_reached: s.eof_reached,
            buffering: s.buffering,
            buffered: s.buffered,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum EndReason {
    Eof,
    Error,
    Quit,
}

impl From<lc::EndReason> for EndReason {
    fn from(r: lc::EndReason) -> Self {
        match r {
            lc::EndReason::Eof => EndReason::Eof,
            lc::EndReason::Error => EndReason::Error,
            lc::EndReason::Quit => EndReason::Quit,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SeekPrecision {
    Default,
    Keyframes,
    Exact,
}

impl From<SeekPrecision> for lc::SeekPrecision {
    fn from(p: SeekPrecision) -> Self {
        match p {
            SeekPrecision::Default => lc::SeekPrecision::Default,
            SeekPrecision::Keyframes => lc::SeekPrecision::Keyframes,
            SeekPrecision::Exact => lc::SeekPrecision::Exact,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SubtitleMode {
    Auto,
    Always,
    Off,
}

impl From<lc::SubtitleMode> for SubtitleMode {
    fn from(m: lc::SubtitleMode) -> Self {
        match m {
            lc::SubtitleMode::Auto => SubtitleMode::Auto,
            lc::SubtitleMode::Always => SubtitleMode::Always,
            lc::SubtitleMode::Off => SubtitleMode::Off,
        }
    }
}

impl From<SubtitleMode> for lc::SubtitleMode {
    fn from(m: SubtitleMode) -> Self {
        match m {
            SubtitleMode::Auto => lc::SubtitleMode::Auto,
            SubtitleMode::Always => lc::SubtitleMode::Always,
            SubtitleMode::Off => lc::SubtitleMode::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct WindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

impl From<lc::WindowGeometry> for WindowGeometry {
    fn from(g: lc::WindowGeometry) -> Self {
        WindowGeometry { x: g.x, y: g.y, width: g.width, height: g.height, maximized: g.maximized }
    }
}

impl From<WindowGeometry> for lc::WindowGeometry {
    fn from(g: WindowGeometry) -> Self {
        lc::WindowGeometry { x: g.x, y: g.y, width: g.width, height: g.height, maximized: g.maximized }
    }
}

/// How the window is sized when opening a video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum WindowSize {
    Half,
    Original,
    Double,
    Custom,
}

impl From<lc::settings::WindowSize> for WindowSize {
    fn from(w: lc::settings::WindowSize) -> Self {
        use lc::settings::WindowSize as W;
        match w {
            W::Half => WindowSize::Half,
            W::Original => WindowSize::Original,
            W::Double => WindowSize::Double,
            W::Custom => WindowSize::Custom,
        }
    }
}

impl From<WindowSize> for lc::settings::WindowSize {
    fn from(w: WindowSize) -> Self {
        use lc::settings::WindowSize as W;
        match w {
            WindowSize::Half => W::Half,
            WindowSize::Original => W::Original,
            WindowSize::Double => W::Double,
            WindowSize::Custom => W::Custom,
        }
    }
}

/// Text subtitle size (mpv `sub-scale` 0.75, 1, 1.25, 1.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SubtitleSize {
    Small,
    Normal,
    Large,
    ExtraLarge,
}

impl From<lc::SubtitleSize> for SubtitleSize {
    fn from(s: lc::SubtitleSize) -> Self {
        match s {
            lc::SubtitleSize::Small => SubtitleSize::Small,
            lc::SubtitleSize::Normal => SubtitleSize::Normal,
            lc::SubtitleSize::Large => SubtitleSize::Large,
            lc::SubtitleSize::ExtraLarge => SubtitleSize::ExtraLarge,
        }
    }
}

impl From<SubtitleSize> for lc::SubtitleSize {
    fn from(s: SubtitleSize) -> Self {
        match s {
            SubtitleSize::Small => lc::SubtitleSize::Small,
            SubtitleSize::Normal => lc::SubtitleSize::Normal,
            SubtitleSize::Large => lc::SubtitleSize::Large,
            SubtitleSize::ExtraLarge => lc::SubtitleSize::ExtraLarge,
        }
    }
}

/// How playback repeats: not at all, the current file, or the whole folder playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Repeat {
    Off,
    File,
    Folder,
}

impl From<Repeat> for lc::Repeat {
    fn from(r: Repeat) -> Self {
        match r {
            Repeat::Off => lc::Repeat::Off,
            Repeat::File => lc::Repeat::File,
            Repeat::Folder => lc::Repeat::Folder,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Settings {
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    pub subtitle_mode: SubtitleMode,
    pub subtitle_scale: SubtitleSize,
    /// Dark box behind text subtitles.
    pub subtitle_background: bool,
    pub volume: u32,
    pub remember_position: bool,
    /// Keep the list of recent files (empty start screen, File menu).
    pub remember_recent: bool,
    /// Compress the dynamics and lift the centre channel so speech is easier to follow.
    pub clearer_dialogue: bool,
    /// mpv name of the audio output device; `None` follows the system default.
    pub audio_device: Option<String>,
    pub hardware_decoding: bool,
    pub seek_step_secs: u32,
    pub volume_step: u32,
    /// Automatic updates: `None` follows the installer's choice (or defaults to enabled).
    pub auto_update: Option<bool>,
    /// Interface language code; `None` until chosen in the app.
    pub ui_language: Option<String>,
    pub window_size: WindowSize,
    pub window: Option<WindowGeometry>,
    /// Level the horizon of Insta360 360 videos with the camera's motion data.
    pub level_horizon: bool,
    /// Quality of the video sent to a TV when it has to be converted.
    pub cast_quality: CastQuality,
    /// TVs found before, most recent first (probed directly when the TV does not answer the search).
    pub cast_known_tvs: Vec<KnownTv>,
    /// Which speech model generates subtitles.
    pub speech_model: SpeechModel,
    /// ISO 639-1 code of the language the speech is in; `None` lets whisper detect it.
    pub speech_language: Option<String>,
    /// Speed of the accurate model on this Mac, in times real time (measured once).
    pub speech_turbo_rtf: Option<f64>,
    /// Which local model translates subtitles: automatic (from this Mac's memory), light or accurate.
    pub translation_choice: TranslationChoice,
    /// Translate subtitles by themselves when they are in another language than the one wanted.
    pub translate_auto: bool,
    /// The user asked not to be offered the automatic translation again.
    pub translate_never_ask: bool,
}

/// The model that recognizes the speech: automatic, accurate (large) or fast (small).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SpeechModel {
    Auto,
    Accurate,
    Fast,
}

impl From<lc::speech::ModelChoice> for SpeechModel {
    fn from(m: lc::speech::ModelChoice) -> Self {
        match m {
            lc::speech::ModelChoice::Auto => SpeechModel::Auto,
            lc::speech::ModelChoice::Accurate => SpeechModel::Accurate,
            lc::speech::ModelChoice::Fast => SpeechModel::Fast,
        }
    }
}

impl From<SpeechModel> for lc::speech::ModelChoice {
    fn from(m: SpeechModel) -> Self {
        match m {
            SpeechModel::Auto => lc::speech::ModelChoice::Auto,
            SpeechModel::Accurate => lc::speech::ModelChoice::Accurate,
            SpeechModel::Fast => lc::speech::ModelChoice::Fast,
        }
    }
}

/// The local translation model: automatic (from this Mac's memory), Hy-MT3 1.8B (light) or Hy-MT3 7B (accurate).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TranslationChoice {
    Auto,
    Light,
    Accurate,
}

impl From<lc::speech::TranslationChoice> for TranslationChoice {
    fn from(c: lc::speech::TranslationChoice) -> Self {
        match c {
            lc::speech::TranslationChoice::Auto => TranslationChoice::Auto,
            lc::speech::TranslationChoice::Light => TranslationChoice::Light,
            lc::speech::TranslationChoice::Accurate => TranslationChoice::Accurate,
        }
    }
}

impl From<TranslationChoice> for lc::speech::TranslationChoice {
    fn from(c: TranslationChoice) -> Self {
        match c {
            TranslationChoice::Auto => lc::speech::TranslationChoice::Auto,
            TranslationChoice::Light => lc::speech::TranslationChoice::Light,
            TranslationChoice::Accurate => lc::speech::TranslationChoice::Accurate,
        }
    }
}

impl From<lc::Settings> for Settings {
    fn from(s: lc::Settings) -> Self {
        Settings {
            audio_languages: s.audio_languages,
            subtitle_languages: s.subtitle_languages,
            subtitle_mode: s.subtitle_mode.into(),
            subtitle_scale: s.subtitle_scale.into(),
            subtitle_background: s.subtitle_background,
            volume: s.volume,
            remember_position: s.remember_position,
            remember_recent: s.remember_recent,
            clearer_dialogue: s.clearer_dialogue,
            audio_device: s.audio_device,
            hardware_decoding: s.hardware_decoding,
            seek_step_secs: s.seek_step_secs,
            volume_step: s.volume_step,
            auto_update: s.auto_update,
            ui_language: s.ui_language,
            window_size: s.window_size.into(),
            window: s.window.map(Into::into),
            level_horizon: s.level_horizon,
            cast_quality: s.cast_quality.into(),
            cast_known_tvs: s.cast_known_tvs.into_iter().map(Into::into).collect(),
            speech_model: s.speech_model.into(),
            speech_language: s.speech_language,
            speech_turbo_rtf: s.speech_turbo_rtf,
            translation_choice: s.translation_choice.into(),
            translate_auto: s.translate_auto,
            translate_never_ask: s.translate_never_ask,
        }
    }
}

impl Settings {
    /// The core settings with the fields this mirror carries replaced and every other field taken from
    /// `base`, so a setting the Mac app does not show (cast quality, speech, translation...) is never reset.
    // Every core field is mirrored now; `base` keeps a field the core adds later from being reset.
    #[allow(clippy::needless_update, unused_variables)]
    fn overlay(self, base: lc::Settings) -> lc::Settings {
        lc::Settings {
            audio_languages: self.audio_languages,
            subtitle_languages: self.subtitle_languages,
            subtitle_mode: self.subtitle_mode.into(),
            subtitle_scale: self.subtitle_scale.into(),
            subtitle_background: self.subtitle_background,
            volume: self.volume,
            remember_position: self.remember_position,
            remember_recent: self.remember_recent,
            clearer_dialogue: self.clearer_dialogue,
            audio_device: self.audio_device,
            hardware_decoding: self.hardware_decoding,
            seek_step_secs: self.seek_step_secs,
            volume_step: self.volume_step,
            auto_update: self.auto_update,
            ui_language: self.ui_language,
            window_size: self.window_size.into(),
            window: self.window.map(Into::into),
            level_horizon: self.level_horizon,
            cast_quality: self.cast_quality.into(),
            cast_known_tvs: self.cast_known_tvs.into_iter().map(Into::into).collect(),
            speech_model: self.speech_model.into(),
            speech_language: self.speech_language,
            speech_turbo_rtf: self.speech_turbo_rtf,
            translation_choice: self.translation_choice.into(),
            translate_auto: self.translate_auto,
            translate_never_ask: self.translate_never_ask,
            ..base
        }
    }

    /// Converts for the player: the fields the app does not mirror keep the value last loaded or saved.
    fn into_core(self) -> lc::Settings {
        self.overlay(last_core_settings())
    }
}

/// The core settings as last loaded or saved by this process: the base the mirrored fields are laid over.
static LAST_CORE: std::sync::Mutex<Option<lc::Settings>> = std::sync::Mutex::new(None);

fn last_core_settings() -> lc::Settings {
    LAST_CORE.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

fn remember_core_settings(settings: &lc::Settings) {
    *LAST_CORE.lock().unwrap_or_else(|e| e.into_inner()) = Some(settings.clone());
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Dirs {
    pub config_dir: String,
    pub data_dir: String,
}

fn path_string(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

impl From<lc::Dirs> for Dirs {
    fn from(d: lc::Dirs) -> Self {
        Dirs { config_dir: path_string(&d.config_dir), data_dir: path_string(&d.data_dir) }
    }
}

/// The per-file playback preferences the Mac menus show: the delays remembered for the current file.
#[derive(Debug, Clone, Copy, Default, PartialEq, uniffi::Record)]
pub struct FilePrefs {
    /// Subtitle delay in seconds; `None` when none is set for the file.
    pub sub_delay: Option<f64>,
    /// Audio delay in seconds; `None` when none is set for the file.
    pub audio_delay: Option<f64>,
    /// Rotation added to the file's own, in clockwise degrees (0, 90, 180 or 270); `None` when none is set.
    pub rotation: Option<u32>,
}

/// The playlist the player is going through, in playback order.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlaylistInfo {
    pub items: Vec<String>,
    /// Position of the current file in `items` (from 0).
    pub index: u64,
}

/// An audio output device as mpv lists it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AudioDevice {
    /// The mpv name (`coreaudio/...`), what the setting stores.
    pub name: String,
    pub description: String,
}

/// One recent file with how far it was watched.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RecentEntry {
    pub path: String,
    pub position: f64,
    pub duration: f64,
    pub opened_at: u64,
}

impl From<&lc::RecentEntry> for RecentEntry {
    fn from(e: &lc::RecentEntry) -> Self {
        RecentEntry { path: path_string(&e.path), position: e.position, duration: e.duration, opened_at: e.opened_at }
    }
}

/// One extra mpv option (`key=value`), applied after the defaults.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MpvOption {
    pub key: String,
    pub value: String,
}

// ---------------------------------------------------------------- foreign traits

/// Receives player events. Implemented in Swift. Methods run on the player's event thread: keep
/// them short and hop to the main thread.
#[uniffi::export(with_foreign)]
pub trait PlayerListener: Send + Sync {
    fn on_state_changed(&self, state: PlaybackState);
    fn on_file_loaded(&self, info: MediaInfo);
    fn on_end_of_file(&self, reason: EndReason);
    fn on_error(&self, message: String);
    /// Playback (re)started after loading or seeking; the first call after `on_file_loaded` means the first frame is on screen.
    fn on_playback_restarted(&self);
    /// The track list of the loaded file changed (a subtitle file was added or removed). Never called
    /// before `on_file_loaded` for the same file.
    fn on_tracks_changed(&self, tracks: Vec<Track>);
    /// The 360 mode of the current file changed after loading (a manual choice, see `Player::set_projection`).
    fn on_projection_changed(&self, projection: Projection);
    /// An Insta360 file plays slowly on this Mac and has no LRV preview to fall back to.
    fn on_slow_playback(&self);
}

/// What the app provides to the OpenGL render API. Implemented in Swift.
#[uniffi::export(with_foreign)]
pub trait RenderHost: Send + Sync {
    /// Address of the OpenGL function `name` (for example via `dlsym`), or 0.
    fn get_proc_address(&self, name: String) -> u64;
    /// A new frame is ready: schedule a redraw. Returns quickly, from an arbitrary thread.
    fn on_frame_ready(&self);
}

struct ListenerAdapter(Arc<dyn PlayerListener>);

impl lc::PlayerListener for ListenerAdapter {
    fn on_state_changed(&self, state: lc::PlaybackState) {
        self.0.on_state_changed(state.into());
    }
    fn on_file_loaded(&self, info: lc::MediaInfo) {
        self.0.on_file_loaded(info.into());
    }
    fn on_end_of_file(&self, reason: lc::EndReason) {
        self.0.on_end_of_file(reason.into());
    }
    fn on_error(&self, message: String) {
        self.0.on_error(message);
    }
    fn on_playback_restarted(&self) {
        self.0.on_playback_restarted();
    }
    fn on_tracks_changed(&self, tracks: Vec<lc::Track>) {
        self.0.on_tracks_changed(tracks.into_iter().map(Into::into).collect());
    }
    fn on_projection_changed(&self, projection: lc::Projection) {
        self.0.on_projection_changed(projection.into());
    }
    fn on_slow_playback(&self) {
        self.0.on_slow_playback();
    }
}

struct HostAdapter(Arc<dyn RenderHost>);

impl lc::RenderHost for HostAdapter {
    fn get_proc_address(&self, name: String) -> u64 {
        self.0.get_proc_address(name)
    }
    fn on_frame_ready(&self) {
        self.0.on_frame_ready();
    }
}

// ---------------------------------------------------------------- Player

/// The player. Create one per window; call `shutdown()` before dropping the last reference.
#[derive(uniffi::Object)]
pub struct Player {
    inner: Arc<lc::Player>,
}

#[uniffi::export]
impl Player {
    /// `render_api` draws through libmpv's OpenGL render API (needed on macOS); the app then calls
    /// `attach_gl_renderer` before `open`.
    #[uniffi::constructor]
    pub fn new(
        libmpv_path: String,
        data_dir: String,
        render_api: bool,
        mpv_options: Vec<MpvOption>,
        settings: Settings,
        listener: Arc<dyn PlayerListener>,
    ) -> Res<Arc<Player>> {
        let mut config = lc::PlayerConfig::new(PathBuf::from(libmpv_path), PathBuf::from(data_dir));
        config.render_api = render_api;
        config.mpv_options = mpv_options.into_iter().map(|o| (o.key, o.value)).collect();
        config.settings = settings.into_core();
        let inner = lc::Player::new(config, Arc::new(ListenerAdapter(listener)))?;
        Ok(Arc::new(Player { inner }))
    }

    pub fn state(&self) -> PlaybackState {
        self.inner.state().into()
    }

    pub fn open(&self, path: String) -> Res<()> {
        Ok(self.inner.open(Path::new(&path))?)
    }

    pub fn toggle_pause(&self) -> Res<()> {
        Ok(self.inner.toggle_pause()?)
    }

    pub fn set_paused(&self, paused: bool) -> Res<()> {
        Ok(self.inner.set_paused(paused)?)
    }

    pub fn seek_absolute(&self, secs: f64) -> Res<()> {
        Ok(self.inner.seek_absolute(secs)?)
    }

    pub fn seek_absolute_with(&self, secs: f64, precision: SeekPrecision) -> Res<()> {
        Ok(self.inner.seek_absolute_with(secs, precision.into())?)
    }

    pub fn seek_relative(&self, secs: f64) -> Res<()> {
        Ok(self.inner.seek_relative(secs)?)
    }

    pub fn frame_step(&self) -> Res<()> {
        Ok(self.inner.frame_step()?)
    }

    pub fn frame_back_step(&self) -> Res<()> {
        Ok(self.inner.frame_back_step()?)
    }

    pub fn set_volume(&self, volume: f64) -> Res<()> {
        Ok(self.inner.set_volume(volume)?)
    }

    pub fn set_muted(&self, muted: bool) -> Res<()> {
        Ok(self.inner.set_muted(muted)?)
    }

    pub fn set_speed(&self, speed: f64) -> Res<()> {
        Ok(self.inner.set_speed(speed)?)
    }

    /// `None` restores the video's own aspect ratio.
    pub fn set_aspect_override(&self, ratio: Option<f64>) -> Res<()> {
        Ok(self.inner.set_aspect_override(ratio)?)
    }

    pub fn select_audio(&self, id: i64) -> Res<()> {
        Ok(self.inner.select_audio(id)?)
    }

    /// `None` turns subtitles off.
    pub fn select_subtitle(&self, id: Option<i64>) -> Res<()> {
        Ok(self.inner.select_subtitle(id)?)
    }

    pub fn add_subtitle_file(&self, path: String) -> Res<()> {
        Ok(self.inner.add_subtitle_file(Path::new(&path))?)
    }

    /// Keeps subtitles above a strip `inset_px` tall at the bottom of a window `window_height_px`
    /// tall (both in the video view's backing pixels); `None` puts them back. Cheap: meant for
    /// every step of the control bar's animation, skipping unchanged values on the caller's side.
    pub fn set_subtitle_bottom_inset(&self, inset_px: Option<u32>, window_height_px: u32) -> Res<()> {
        Ok(self.inner.set_subtitle_bottom_inset(inset_px, window_height_px)?)
    }

    pub fn next_chapter(&self) -> Res<()> {
        Ok(self.inner.next_chapter()?)
    }

    pub fn previous_chapter(&self) -> Res<()> {
        Ok(self.inner.previous_chapter()?)
    }

    pub fn screenshot(&self, path: String) -> Res<()> {
        Ok(self.inner.screenshot(Path::new(&path))?)
    }

    /// Returns whether a next file existed.
    pub fn next_in_folder(&self) -> Res<bool> {
        Ok(self.inner.next_in_folder()?)
    }

    pub fn previous_in_folder(&self) -> Res<bool> {
        Ok(self.inner.previous_in_folder()?)
    }

    /// `[index, count]` (1-based index) of the current file in its folder, or empty when unknown.
    pub fn folder_position(&self) -> Vec<u64> {
        self.inner.folder_position().map(|(i, n)| vec![i as u64, n as u64]).unwrap_or_default()
    }

    /// Applies new settings at runtime (language preferences and subtitle mode for the next file,
    /// hardware decoding and position memory immediately).
    pub fn update_settings(&self, settings: Settings) -> Res<()> {
        Ok(self.inner.update_settings(settings.into_core())?)
    }

    /// Opens several files as one playlist, in the given order, replacing the folder playlist.
    pub fn open_files(&self, paths: Vec<String>) -> Res<()> {
        Ok(self.inner.open_files(paths.iter().map(PathBuf::from))?)
    }

    /// Repeat mode: `File` loops the current file in mpv, `Folder` makes the folder playlist wrap.
    pub fn set_repeat(&self, repeat: Repeat) -> Res<()> {
        let mode: lc::Repeat = repeat.into();
        self.inner.mpv_command(&["set", "loop-file", if mode == lc::Repeat::File { "inf" } else { "no" }])?;
        Ok(self.inner.set_repeat(mode)?)
    }

    /// Shuffle for the current and future playlists: random order without repeats, the current file first.
    pub fn set_shuffle(&self, enabled: bool) -> Res<()> {
        Ok(self.inner.set_shuffle(enabled)?)
    }

    /// Whether the current playlist is played in shuffled order.
    pub fn is_shuffled(&self) -> bool {
        self.inner.is_shuffled()
    }

    /// The playlist in playback order (folder or files opened together); `None` before any file.
    pub fn playlist(&self) -> Option<PlaylistInfo> {
        self.inner.playlist().map(|list| PlaylistInfo {
            items: list.items().iter().map(|p| p.to_string_lossy().into_owned()).collect(),
            index: list.index() as u64,
        })
    }

    /// Plays the playlist row `index`, which must still be `path` (a stale row is ignored: false).
    pub fn play_playlist_item(&self, index: u64, path: String) -> Res<bool> {
        Ok(self.inner.play_playlist_item(index as usize, Path::new(&path))?)
    }

    /// Sets and remembers a clockwise rotation added to the file's own: 0, 90, 180 or 270 degrees.
    pub fn set_rotation(&self, degrees: u32) -> Res<()> {
        Ok(self.inner.set_rotation(degrees)?)
    }

    /// The rotation in the file's own metadata, before the user's.
    pub fn source_rotation(&self) -> Res<u32> {
        Ok(self.inner.source_rotation()?)
    }

    /// Crops the black bars until the picture fills the window (always off for 360 video).
    pub fn set_fill_screen(&self, enabled: bool) -> Res<()> {
        Ok(self.inner.set_fill_screen(enabled)?)
    }

    /// Loops `start`..`end` of the file at `path`, or clears the loop when either is `None`. False, changing
    /// nothing, when `path` is not the file that is loaded.
    pub fn set_ab_loop(&self, path: String, start: Option<f64>, end: Option<f64>) -> Res<bool> {
        Ok(self.inner.set_ab_loop(&path, start.zip(end))?)
    }

    /// Delays remembered for the current file.
    pub fn file_preferences(&self) -> FilePrefs {
        let prefs = self.inner.file_preferences();
        FilePrefs { sub_delay: prefs.sub_delay, audio_delay: prefs.audio_delay, rotation: prefs.rotation }
    }

    /// Subtitle delay of the current file in seconds (saved with the file's preferences).
    pub fn set_subtitle_delay(&self, seconds: f64) -> Res<()> {
        Ok(self.inner.set_subtitle_delay(seconds)?)
    }

    /// Audio delay of the current file in seconds (saved with the file's preferences).
    pub fn set_audio_delay(&self, seconds: f64) -> Res<()> {
        Ok(self.inner.set_audio_delay(seconds)?)
    }

    /// Audio output devices mpv lists now. An empty list means unknown.
    pub fn audio_devices(&self) -> Res<Vec<AudioDevice>> {
        Ok(self.inner.audio_devices()?.into_iter().map(|(name, description)| AudioDevice { name, description }).collect())
    }

    // Render API. Call these on the thread that owns the current OpenGL context.

    pub fn attach_gl_renderer(&self, host: Arc<dyn RenderHost>) -> Res<()> {
        Ok(self.inner.attach_gl_renderer(Arc::new(HostAdapter(host)))?)
    }

    /// Always draws (the last frame again when mpv has no new one), flipped vertically when `flip_y`
    /// is set. Returns whether mpv reported a new frame; call `report_swap` after presenting only then.
    pub fn render_frame(&self, fbo: i32, width: i32, height: i32, flip_y: bool) -> Res<bool> {
        Ok(self.inner.render_frame(fbo, width, height, flip_y)?)
    }

    /// The projection in effect for the current file (the manual choice, else the file's metadata).
    pub fn projection(&self) -> Projection {
        self.inner.projection().into()
    }

    /// The projection to draw right now: `projection()` with the level that follows the camera's motion
    /// frame by frame when the file has a continuous level. Read it before each frame.
    pub fn shown_projection(&self) -> Projection {
        self.inner.shown_projection().into()
    }

    /// Forces 360 on or off for the current file; `None` follows the file again. The listener's
    /// `on_projection_changed` reports the result.
    pub fn set_projection(&self, choice: Option<ProjectionOverride>) -> Res<()> {
        Ok(self.inner.set_projection(choice.map(Into::into))?)
    }

    /// The current 360 view. Cheap, safe to call from the main thread.
    pub fn view(&self) -> ViewState {
        self.inner.view().into()
    }

    /// Looks at `yaw`, `pitch` with a horizontal field of view `fov` (all degrees; clamped by the core).
    /// Cheap and non-blocking, meant to be called every frame of a drag. No effect on flat video.
    pub fn set_view(&self, yaw: f64, pitch: f64, fov: f64) -> Res<()> {
        Ok(self.inner.set_view(yaw, pitch, fov)?)
    }

    /// Turns the view by `dyaw` (right +) and `dpitch` (up +) degrees.
    pub fn rotate_view(&self, dyaw: f64, dpitch: f64) -> Res<()> {
        Ok(self.inner.rotate_view(dyaw, dpitch)?)
    }

    /// Zooms by `factor` (> 1 zooms in).
    pub fn zoom_view(&self, factor: f64) -> Res<()> {
        Ok(self.inner.zoom_view(factor)?)
    }

    /// Back to the initial direction and a 90 degree field of view.
    pub fn reset_view(&self) -> Res<()> {
        Ok(self.inner.reset_view()?)
    }

    /// Reads an mpv property as text (for example `video-params/gamma`); an error when it is unavailable.
    pub fn mpv_property(&self, name: String) -> Res<String> {
        Ok(self.inner.mpv_property(&name)?)
    }

    /// Sets an mpv property or option at runtime (the output colour options for HDR on an EDR screen).
    pub fn set_mpv_property(&self, name: String, value: String) -> Res<()> {
        Ok(self.inner.set_mpv_property(&name, &value)?)
    }

    pub fn report_swap(&self) {
        self.inner.report_swap();
    }

    pub fn detach_renderer(&self) {
        self.inner.detach_renderer();
    }

    /// Saves the resume position and stops the event thread. Safe to call more than once.
    pub fn shutdown(&self) {
        self.inner.shutdown();
    }
}

// ---------------------------------------------------------------- RecentHistory

/// The list of recently opened files (`recent.json` in the data folder). Calls may block on slow disks
/// or network paths: use them off the main thread.
#[derive(uniffi::Object)]
pub struct RecentHistory {
    list: std::sync::Mutex<lc::RecentList>,
}

impl RecentHistory {
    fn locked(&self) -> std::sync::MutexGuard<'_, lc::RecentList> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[uniffi::export]
impl RecentHistory {
    #[uniffi::constructor]
    pub fn new(data_dir: String) -> Arc<RecentHistory> {
        Arc::new(RecentHistory { list: std::sync::Mutex::new(lc::RecentList::load(Path::new(&data_dir))) })
    }

    /// The files, newest first, without those that no longer exist.
    pub fn entries(&self) -> Vec<RecentEntry> {
        self.locked().entries_existing().iter().map(Into::into).collect()
    }

    /// Records a file with its position and duration (seconds) and saves the list.
    pub fn touch(&self, path: String, position: f64, duration: f64) -> Res<()> {
        let mut list = self.locked();
        list.touch(Path::new(&path), position, duration);
        list.entries_existing();
        Ok(list.save()?)
    }

    /// Forgets every file and saves the empty list.
    pub fn clear(&self) -> Res<()> {
        let mut list = self.locked();
        list.clear();
        Ok(list.save()?)
    }
}

// ---------------------------------------------------------------- ThumbnailGenerator

/// Produces and caches JPEG thumbnails on its own libmpv instance.
#[derive(uniffi::Object)]
pub struct ThumbnailGenerator {
    inner: lc::ThumbnailGenerator,
}

#[uniffi::export]
impl ThumbnailGenerator {
    #[uniffi::constructor]
    pub fn new(libmpv_path: String, cache_dir: String) -> Res<Arc<ThumbnailGenerator>> {
        // dlopen is reference counted: this shares the library with any Player.
        let lib = lc::mpv::MpvLib::load(Path::new(&libmpv_path))?;
        let inner = lc::ThumbnailGenerator::new(lib, Path::new(&cache_dir))?;
        Ok(Arc::new(ThumbnailGenerator { inner }))
    }

    /// Path of the JPEG for the frame at `secs`, generating it when it is not cached.
    pub fn thumbnail_at(&self, path: String, secs: f64) -> Res<String> {
        Ok(path_string(&self.inner.thumbnail_at(Path::new(&path), secs)?))
    }

    /// Path of the JPEG cover art of an audio file, extracting it when it is not cached. `None` for
    /// video files and for audio files without a cover.
    pub fn cover_art(&self, path: String) -> Res<Option<String>> {
        Ok(self.inner.cover_art(Path::new(&path))?.map(|p| path_string(&p)))
    }

    pub fn shutdown(&self) {
        self.inner.shutdown();
    }
}

// ---------------------------------------------------------------- free functions

/// Loads `<dir>/settings.toml`, creating it with defaults when missing. `language` is the user's
/// interface language (a BCP-47 tag such as "it-IT"); it only picks the first-run audio and
/// subtitle languages, an existing file is left as it is. `None` falls back to the environment.
#[uniffi::export]
pub fn load_settings(dir: String, language: Option<String>) -> Res<Settings> {
    let core = lc::Settings::load_with_language(Path::new(&dir), language.as_deref())?;
    remember_core_settings(&core);
    Ok(core.into())
}

#[uniffi::export]
pub fn save_settings(settings: Settings, dir: String) -> Res<()> {
    save_settings_in(settings, Path::new(&dir))
}

/// Held while the settings file is read and written back, so that the one-time cleanup of the saved keys
/// and a save of the window never overwrite each other.
static SETTINGS_FILE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Saves the mirrored fields over the settings stored in `dir`: every other stored field stays as it is.
fn save_settings_in(settings: Settings, dir: &Path) -> Res<()> {
    let _file = SETTINGS_FILE.lock().unwrap_or_else(|e| e.into_inner());
    let base = if dir.join(lc::settings::SETTINGS_FILE).is_file() { lc::Settings::load(dir).ok() } else { None };
    let core = settings.overlay(base.unwrap_or_else(last_core_settings));
    core.save(dir)?;
    remember_core_settings(&core);
    Ok(())
}

/// Removes, once, the API keys that earlier versions kept in the macOS Keychain for the online translation
/// services (the translation never leaves this Mac now). Returns how many were removed. The setting
/// `credentials_cleaned` records that it ran, so a later start does nothing; a failure is logged and tried
/// again at the next start. A debug build cleans nothing unless `LANTERNA_DEBUG_KEYCHAIN_PREFIX` names a
/// test entry under `Lanterna/test`. Blocks on the Keychain: call it off the main thread.
#[uniffi::export]
pub fn clean_saved_keys(dir: String) -> u32 {
    clean_saved_keys_with(Path::new(&dir), &speech::keychain::legacy_prefix(), speech::keychain::delete_legacy_keys)
}

fn clean_saved_keys_with(dir: &Path, prefix: &str, delete: impl FnOnce(&str) -> Result<usize, String>) -> u32 {
    {
        let _file = SETTINGS_FILE.lock().unwrap_or_else(|e| e.into_inner());
        match lc::Settings::load(dir) {
            Ok(settings) if settings.credentials_cleaned => return 0,
            Ok(_) => {}
            Err(e) => {
                log::warn!("keychain cleanup: cannot read the settings: {e}");
                return 0;
            }
        }
    }
    if prefix.is_empty() {
        return 0;
    }
    let removed = match delete(prefix) {
        Ok(count) => count,
        Err(e) => {
            log::warn!("keychain cleanup failed ({e}); it will run again at the next start");
            return 0;
        }
    };
    log::info!("keychain cleanup: removed {removed} saved key(s)");
    // Only the real cleanup is remembered: a test prefix must not stop the real one from running later.
    if prefix == speech::keychain::LEGACY_SERVICE {
        let _file = SETTINGS_FILE.lock().unwrap_or_else(|e| e.into_inner());
        match lc::Settings::load(dir) {
            Ok(mut settings) => {
                settings.credentials_cleaned = true;
                match settings.save(dir) {
                    Ok(()) => {
                        if let Some(last) = LAST_CORE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                            last.credentials_cleaned = true;
                        }
                    }
                    Err(e) => log::warn!("keychain cleanup: cannot save the settings: {e}"),
                }
            }
            Err(e) => log::warn!("keychain cleanup: cannot read the settings: {e}"),
        }
    }
    u32::try_from(removed).unwrap_or(u32::MAX)
}

/// Config and data directories (`~/Library/Application Support/Lanterna` on macOS).
#[uniffi::export]
pub fn default_dirs() -> Dirs {
    lc::default_dirs().into()
}

/// The view a video with this projection starts with (its metadata direction, a 90 degree field).
#[uniffi::export]
pub fn initial_view(projection: Projection) -> ViewState {
    lc::ViewState::initial(&projection.into()).into()
}

/// The other lens file of an Insta360 pair (`_00_` <-> `_10_`), whether or not it exists; `None` for any other file.
#[uniffi::export]
pub fn insta360_twin_of(path: String) -> Option<String> {
    lc::insta360::twin_of(Path::new(&path)).map(|p| p.to_string_lossy().into_owned())
}

/// Two-letter language code of the operating system.
#[uniffi::export]
pub fn os_language() -> String {
    lc::os_language()
}

/// Extensions treated as video, lowercase without the dot.
#[uniffi::export]
pub fn video_extensions() -> Vec<String> {
    lc::formats::VIDEO_EXTENSIONS.iter().map(|e| e.to_string()).collect()
}

/// Extensions treated as audio, lowercase without the dot.
#[uniffi::export]
pub fn audio_extensions() -> Vec<String> {
    lc::formats::AUDIO_EXTENSIONS.iter().map(|e| e.to_string()).collect()
}

/// Kind of media a path is by its extension, `None` when it is not a media file.
#[uniffi::export]
pub fn media_kind_of_path(path: String) -> Option<MediaKind> {
    lc::formats::kind_of_path(Path::new(&path)).map(Into::into)
}

/// Whether the path has a video or audio extension.
#[uniffi::export]
pub fn is_media_file(path: String) -> bool {
    lc::formats::is_media_file(Path::new(&path))
}

/// Seconds before the end from which a file counts as watched to the end.
#[uniffi::export]
pub fn resume_end_margin() -> f64 {
    lc::ResumeRules::default().end_margin
}

/// Whether two paths name the same file the way the recent list compares them.
#[uniffi::export]
pub fn same_recent_file(a: String, b: String) -> bool {
    lc::recent::same_recent_file(Path::new(&a), Path::new(&b))
}

#[cfg(test)]
mod keychain_cleanup_tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("lanterna-clean-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cleaned(dir: &Path) -> bool {
        lc::Settings::load(dir).map(|s| s.credentials_cleaned).unwrap_or(false)
    }

    #[test]
    fn the_real_cleanup_is_remembered_and_runs_only_once() {
        let dir = scratch("once");
        let real = speech::keychain::LEGACY_SERVICE;
        assert_eq!(clean_saved_keys_with(&dir, real, |_| Ok(3)), 3);
        assert!(cleaned(&dir));
        assert_eq!(clean_saved_keys_with(&dir, real, |_| panic!("must not run twice")), 0);
    }

    #[test]
    fn a_failed_cleanup_is_not_remembered_so_it_runs_again() {
        let dir = scratch("failed");
        let real = speech::keychain::LEGACY_SERVICE;
        assert_eq!(clean_saved_keys_with(&dir, real, |_| Err("locked".into())), 0);
        assert!(!cleaned(&dir));
        assert_eq!(clean_saved_keys_with(&dir, real, |_| Ok(1)), 1);
        assert!(cleaned(&dir));
    }

    #[test]
    fn a_test_prefix_never_marks_the_real_cleanup_as_done() {
        let dir = scratch("test-prefix");
        assert_eq!(clean_saved_keys_with(&dir, "Lanterna/test", |_| Ok(2)), 2);
        assert!(!cleaned(&dir));
    }

    #[test]
    fn an_empty_prefix_touches_nothing() {
        let dir = scratch("empty");
        assert_eq!(clean_saved_keys_with(&dir, "", |_| panic!("must not run")), 0);
        assert!(!cleaned(&dir));
    }
}
