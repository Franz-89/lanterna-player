use lanterna_core as lc;

use crate::mirror::mirror_enum;
use crate::*;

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
        Chapter {
            title: c.title,
            start: c.start,
        }
    }
}

/// Kind of a media file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MediaKind {
    Video,
    Audio,
    Image,
    /// A 3D model: core loads it and the app draws it, mpv never sees it.
    Model,
}

mirror_enum!(lc::MediaKind, MediaKind; Video, Audio, Image, Model);

/// How much of the screen the window takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum WindowLayout {
    /// The normal player window, sized to the picture.
    Full,
    /// The small music window.
    Compact,
}

mirror_enum!(lc::media::profile::WindowLayout, WindowLayout; Full, Compact);

/// Which set of controls the bottom bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BarSet {
    /// The full transport bar.
    Timeline,
    /// The compact transport bar of the music window.
    Compact,
    /// The picture bar.
    Picture,
    /// The bar of a 3D model: navigation and the model controls.
    Model,
}

mirror_enum!(lc::media::profile::BarSet, BarSet; Timeline, Compact, Picture, Model);

/// Which engine opens and draws a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Renderer {
    /// libmpv loads and draws it.
    Mpv,
    /// Core loads it and the app draws it (`Player.model*`).
    Model,
}

mirror_enum!(lc::media::profile::Renderer, Renderer; Mpv, Model);

/// The picture that stands for a file in recents, the media session, the remote and the cast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Artwork {
    /// A frame of the file itself (for a 3D model, the still view core draws).
    Frame,
    /// The cover art of the file or its folder.
    Cover,
}

mirror_enum!(lc::media::profile::Artwork, Artwork; Frame, Cover);

/// How the OS media controls present a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SessionKind {
    Video,
    Music,
    Picture,
}

mirror_enum!(lc::media::profile::SessionKind, SessionKind; Video, Music, Picture);

/// How a remembered position applies to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ResumePolicy {
    /// The configured rules.
    Rules,
    /// The configured rules, for a file longer than the audio minimum.
    LongOnly,
    /// Never remembered.
    Never,
}

mirror_enum!(lc::media::profile::ResumePolicy, ResumePolicy; Rules, LongOnly, Never);

/// What an open dialog offers for one kind of file.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct KindFormats {
    pub kind: MediaKind,
    /// The key of the label in the shared translation catalogs.
    pub label_key: String,
    /// Lowercase, without the dot.
    pub extensions: Vec<String>,
}

impl From<lc::media::formats::KindFormats> for KindFormats {
    fn from(f: lc::media::formats::KindFormats) -> Self {
        KindFormats {
            kind: f.kind.into(),
            label_key: f.label_key.to_owned(),
            extensions: f.extensions.iter().map(|e| (*e).to_owned()).collect(),
        }
    }
}

/// Which media mode a keyboard shortcut applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum KeyScope {
    /// Every mode.
    Any,
    /// Video, audio, 360 views and the empty window.
    Timed,
    /// Flat images.
    Image,
    /// 3D models.
    Model,
}

mirror_enum!(lc::media::profile::KeyScope, KeyScope; Any, Timed, Image, Model);

/// What power hold playback needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum KeepAwake {
    /// Keep the Mac and the display awake.
    Display,
    /// Keep the Mac awake while the display may turn off.
    System,
}

mirror_enum!(lc::media::profile::KeepAwake, KeepAwake; Display, System);

/// Container or codec family of an image file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ImageFormat {
    Jpeg,
    Png,
    Gif,
    Webp,
    Avif,
    Heif,
    Bmp,
    Tiff,
    Ico,
    Tga,
    Qoi,
    Pnm,
    Exr,
    Hdr,
    Dds,
    Psd,
    Jpeg2000,
    Pcx,
    Sgi,
    SunRaster,
    Xbm,
    JpegLs,
    Dpx,
    Xwd,
    JpegXl,
    JpegXr,
    Svg,
    Cur,
    Raw,
}

mirror_enum!(
    lc::ImageFormat,
    ImageFormat;
    Jpeg,
    Png,
    Gif,
    Webp,
    Avif,
    Heif,
    Bmp,
    Tiff,
    Ico,
    Tga,
    Qoi,
    Pnm,
    Exr,
    Hdr,
    Dds,
    Psd,
    Jpeg2000,
    Pcx,
    Sgi,
    SunRaster,
    Xbm,
    JpegLs,
    Dpx,
    Xwd,
    JpegXl,
    JpegXr,
    Svg,
    Cur,
    Raw,
);

/// Image-specific facts about a loaded image file.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImageDetails {
    pub format: Option<ImageFormat>,
    pub animated: bool,
    pub frame_count: Option<u32>,
    pub loop_count: Option<u32>,
    #[uniffi(default = false)]
    pub converted: bool,
    /// The picture has a clip `Player::play_motion` can show (a motion photo or a Live Photo).
    #[uniffi(default = false)]
    pub motion: bool,
    /// The photo has a gain map: on a screen that shows HDR (`Player::set_hdr_screen`) it is shown in
    /// HDR once its own picture is on screen.
    #[uniffi(default = false)]
    pub hdr: bool,
}

/// The screen the picture is shown on, when it shows HDR (see `Player::set_hdr_screen`).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct HdrScreen {
    /// The luminance of SDR white on the screen, in nits.
    pub white_nits: f64,
    /// The luminance the screen reaches for a small bright area, in nits.
    pub peak_nits: f64,
}

impl From<HdrScreen> for lc::HdrScreen {
    fn from(s: HdrScreen) -> Self {
        lc::HdrScreen {
            white_nits: s.white_nits,
            peak_nits: s.peak_nits,
        }
    }
}

/// Point in viewport physical pixels (origin at the viewport's top-left).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct ImagePoint {
    pub x: f64,
    pub y: f64,
}

/// Current zoom and pan state of the loaded image.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct ImageViewState {
    pub scale: f64,
    pub fit: bool,
    pub pannable: bool,
}

impl From<lc::ImageViewState> for ImageViewState {
    fn from(s: lc::ImageViewState) -> Self {
        ImageViewState {
            scale: s.scale,
            fit: s.fit,
            pannable: s.pannable,
        }
    }
}

impl From<lc::ImageDetails> for ImageDetails {
    fn from(d: lc::ImageDetails) -> Self {
        ImageDetails {
            format: d.format.map(Into::into),
            animated: d.animated,
            frame_count: d.frame_count,
            loop_count: d.loop_count,
            converted: d.converted,
            motion: d.motion,
            hdr: d.hdr,
        }
    }
}

impl From<ImageDetails> for lc::ImageDetails {
    fn from(d: ImageDetails) -> Self {
        lc::ImageDetails {
            format: d.format.map(Into::into),
            animated: d.animated,
            frame_count: d.frame_count,
            loop_count: d.loop_count,
            converted: d.converted,
            motion: d.motion,
            hdr: d.hdr,
        }
    }
}

/// The format of a 3D model file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ModelFormat {
    Obj,
    Stl,
    Ply,
    Gltf,
    Glb,
}

mirror_enum!(lc::model3d::ModelFormat, ModelFormat; Obj, Stl, Ply, Gltf, Glb);

/// Something that did not stop a 3D model from opening.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ModelWarning {
    /// A material library or texture the file names does not exist.
    MissingFile { path: String },
    /// A glTF extension that is ignored.
    IgnoredExtension { name: String },
    /// Parts of the file that were left out (for example degenerate faces).
    Skipped { what: String, count: u64 },
}

impl From<lc::model3d::Warning> for ModelWarning {
    fn from(w: lc::model3d::Warning) -> Self {
        use lc::model3d::Warning as W;
        match w {
            W::MissingFile(path) => ModelWarning::MissingFile {
                path: path.to_string_lossy().into_owned(),
            },
            W::IgnoredExtension(name) => ModelWarning::IgnoredExtension { name },
            W::Skipped { what, count } => ModelWarning::Skipped {
                what,
                count: count as u64,
            },
        }
    }
}

/// Facts about a loaded 3D model.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ModelDetails {
    pub format: ModelFormat,
    pub triangles: u64,
    pub vertices: u64,
    pub parts: u32,
    pub textures: u32,
    /// Size of the file in bytes.
    pub file_size: u64,
    pub warnings: Vec<ModelWarning>,
}

impl From<lc::ModelDetails> for ModelDetails {
    fn from(d: lc::ModelDetails) -> Self {
        ModelDetails {
            format: d.format.into(),
            triangles: d.triangles,
            vertices: d.vertices,
            parts: d.parts,
            textures: d.textures,
            file_size: d.file_size,
            warnings: d.warnings.into_iter().map(Into::into).collect(),
        }
    }
}

/// What the player offers for each kind of file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct MediaProfile {
    pub subtitles: bool,
    pub seek_preview: bool,
    pub screenshot: bool,
    pub pip: bool,
    pub frame_step: bool,
    pub click_to_pause: bool,
    pub aspect: bool,
    pub fill_screen: bool,
    pub rotate: bool,
    pub view360: bool,
    pub log_colors: bool,
    pub speech: bool,
    pub series: bool,
    pub auto_hide: bool,
    pub play_pause: bool,
    pub timeline: bool,
    pub volume: bool,
    pub speed: bool,
    pub ab_loop: bool,
    pub cast: bool,
    pub zoom_pan: bool,
    pub slideshow: bool,
    pub sleep_timer: bool,
    pub intro_menu: bool,
    pub picture: bool,
    pub image_pipeline: bool,
    pub info: bool,
    pub layout: WindowLayout,
    pub renderer: Renderer,
    pub bar: BarSet,
    pub keys: KeyScope,
    pub artwork: Artwork,
    pub session: SessionKind,
    pub resume: ResumePolicy,
    pub history: bool,
    pub full_screen: bool,
    pub gear: bool,
    pub display_awake: bool,
}

impl From<lc::MediaProfile> for MediaProfile {
    fn from(p: lc::MediaProfile) -> Self {
        MediaProfile {
            subtitles: p.subtitles,
            seek_preview: p.seek_preview,
            screenshot: p.screenshot,
            pip: p.pip,
            frame_step: p.frame_step,
            click_to_pause: p.click_to_pause,
            aspect: p.aspect,
            fill_screen: p.fill_screen,
            rotate: p.rotate,
            view360: p.view360,
            log_colors: p.log_colors,
            speech: p.speech,
            series: p.series,
            auto_hide: p.auto_hide,
            play_pause: p.play_pause,
            timeline: p.timeline,
            volume: p.volume,
            speed: p.speed,
            ab_loop: p.ab_loop,
            cast: p.cast,
            zoom_pan: p.zoom_pan,
            slideshow: p.slideshow,
            sleep_timer: p.sleep_timer,
            intro_menu: p.intro_menu,
            picture: p.picture,
            image_pipeline: p.image_pipeline,
            info: p.info,
            layout: p.layout.into(),
            renderer: p.renderer.into(),
            bar: p.bar.into(),
            keys: p.keys.into(),
            artwork: p.artwork.into(),
            session: p.session.into(),
            resume: p.resume.into(),
            history: p.history,
            full_screen: p.full_screen,
            gear: p.gear,
            display_awake: p.display_awake,
        }
    }
}

impl From<MediaProfile> for lc::MediaProfile {
    fn from(p: MediaProfile) -> Self {
        lc::MediaProfile {
            subtitles: p.subtitles,
            seek_preview: p.seek_preview,
            screenshot: p.screenshot,
            pip: p.pip,
            frame_step: p.frame_step,
            click_to_pause: p.click_to_pause,
            aspect: p.aspect,
            fill_screen: p.fill_screen,
            rotate: p.rotate,
            view360: p.view360,
            log_colors: p.log_colors,
            speech: p.speech,
            series: p.series,
            auto_hide: p.auto_hide,
            play_pause: p.play_pause,
            timeline: p.timeline,
            volume: p.volume,
            speed: p.speed,
            ab_loop: p.ab_loop,
            cast: p.cast,
            zoom_pan: p.zoom_pan,
            slideshow: p.slideshow,
            sleep_timer: p.sleep_timer,
            intro_menu: p.intro_menu,
            picture: p.picture,
            image_pipeline: p.image_pipeline,
            info: p.info,
            layout: p.layout.into(),
            renderer: p.renderer.into(),
            bar: p.bar.into(),
            keys: p.keys.into(),
            artwork: p.artwork.into(),
            session: p.session.into(),
            resume: p.resume.into(),
            history: p.history,
            full_screen: p.full_screen,
            gear: p.gear,
            display_awake: p.display_awake,
        }
    }
}

/// What the menu rules need to know about the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct CommandContext {
    pub has_media: bool,
    pub profile: MediaProfile,
    pub is_360: bool,
    pub loading: bool,
    pub pip: bool,
    pub playlist_count: u32,
}

impl From<CommandContext> for lc::media::commands::CommandContext {
    fn from(c: CommandContext) -> Self {
        lc::media::commands::CommandContext {
            has_media: c.has_media,
            profile: c.profile.into(),
            is_360: c.is_360,
            loading: c.loading,
            pip: c.pip,
            playlist_count: c.playlist_count as usize,
        }
    }
}

/// Which playback commands a menu offers for a [`CommandContext`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct CommandCapabilities {
    pub subtitles: bool,
    pub aspect: bool,
    pub view360: bool,
    pub pip: bool,
    pub screenshot: bool,
    pub fill_screen: bool,
    pub rotate: bool,
    pub log_colors: bool,
    pub shuffle: bool,
    pub playlist: bool,
}

impl From<lc::media::commands::CommandCapabilities> for CommandCapabilities {
    fn from(c: lc::media::commands::CommandCapabilities) -> Self {
        CommandCapabilities {
            subtitles: c.subtitles,
            aspect: c.aspect,
            view360: c.view360,
            pip: c.pip,
            screenshot: c.screenshot,
            fill_screen: c.fill_screen,
            rotate: c.rotate,
            log_colors: c.log_colors,
            shuffle: c.shuffle,
            playlist: c.playlist,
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
    /// Image-specific facts when `kind` is `Image`, `None` for video and audio.
    #[uniffi(default = None)]
    pub image: Option<ImageDetails>,
    /// Model-specific facts when `kind` is `Model`, `None` for everything else.
    #[uniffi(default = None)]
    pub model: Option<ModelDetails>,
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
            image: m.image.map(Into::into),
            model: m.model.map(Into::into),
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
    /// The audio output carries an encoded bitstream to a receiver: the volume is the receiver's.
    pub audio_passthrough: bool,
    /// A network address with a finite, seekable timeline.
    pub address_seekable: bool,
    /// A network address a seek preview can be made for (finite, not an adaptive stream).
    pub address_preview: bool,
    pub audio_track: Option<i64>,
    pub subtitle_track: Option<i64>,
    /// The second subtitle track shown above or below the primary one.
    pub secondary_subtitle_track: Option<i64>,
    pub eof_reached: bool,
    pub buffering: bool,
    pub buffered: f64,
    /// Whether an image slideshow is running.
    #[uniffi(default = false)]
    pub slideshow: bool,
    /// The clip of a motion photo plays in place of the picture. Pass `slideshow || motion` to
    /// `keepAwake`.
    #[uniffi(default = false)]
    pub motion: bool,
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
            audio_passthrough: s.audio_passthrough,
            address_seekable: s.address_seekable,
            address_preview: s.address_preview,
            audio_track: s.audio_track,
            subtitle_track: s.subtitle_track,
            secondary_subtitle_track: s.secondary_subtitle_track,
            eof_reached: s.eof_reached,
            buffering: s.buffering,
            buffered: s.buffered,
            slideshow: s.slideshow,
            motion: s.motion,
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
