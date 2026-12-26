//! What the player offers for each kind of file. The apps and the rest of core ask for a named ability here
//! instead of comparing kinds, so a new kind of media is one more row in this table. Only `formats.rs`, this file
//! and the detector in `engine/player/media_info.rs` name a `MediaKind`.

use crate::engine::player::{ImageDetails, MediaInfo};
use crate::media::formats::MediaKind;

/// How much of the screen the window takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowLayout {
    /// The normal player window, sized to the picture.
    Full,
    /// The small music window: cover, title lines and a compact bar.
    Compact,
}

/// Which set of controls the bottom bar shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarSet {
    /// The full transport bar with the seek bar and the video buttons.
    Timeline,
    /// The compact transport bar of the music window.
    Compact,
    /// The picture bar: zoom, rotation and slideshow.
    Picture,
    /// The bar of a 3D model: navigation and the model controls, no transport.
    Model,
}

impl BarSet {
    /// The set the window shows: the compact bar only in the compact window when it is framed (not full screen,
    /// not Picture-in-Picture), the timeline bar otherwise.
    pub const fn shown(self, framed: bool) -> Self {
        match self {
            Self::Compact if !framed => Self::Timeline,
            other => other,
        }
    }
}

/// The picture that stands for a file in the recent files, the OS media controls, the phone remote and the cast
/// receiver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Artwork {
    /// A frame of the file itself (a seek preview, the picture, or the still view of a 3D model that core draws).
    Frame,
    /// The cover art of the file or of its folder.
    Cover,
}

/// How the OS media controls present the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionKind {
    /// A video.
    Video,
    /// A music track: title, artist and album.
    Music,
    /// A picture or a 3D model.
    Picture,
}

/// Which engine opens and draws the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renderer {
    /// libmpv loads the file and draws it (video, audio, pictures).
    Mpv,
    /// Core loads the file itself and the host draws the model (see `Player::model`); mpv holds no file.
    Model,
}

/// How a remembered position applies to the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResumePolicy {
    /// The configured rules (minimum position, end margin and duration).
    Rules,
    /// The configured rules, but only for a file longer than the audio minimum duration.
    LongOnly,
    /// Never remembered.
    Never,
}

/// The abilities that depend on the kind of file. Whether a file is open, loading or shown as a sphere is not
/// part of it: the callers combine those states with these flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaProfile {
    /// Subtitles can be shown, loaded, synchronized and translated.
    pub subtitles: bool,
    /// The seek bar shows a preview picture.
    pub seek_preview: bool,
    /// The current picture can be saved.
    pub screenshot: bool,
    /// The window can become the small Picture-in-Picture one.
    pub pip: bool,
    /// Playback can move by one frame.
    pub frame_step: bool,
    /// A click on the picture plays or pauses.
    pub click_to_pause: bool,
    /// The aspect ratio can be changed.
    pub aspect: bool,
    /// The picture can be cropped to fill the screen.
    pub fill_screen: bool,
    /// The picture can be turned.
    pub rotate: bool,
    /// The picture can be shown as a sphere.
    pub view360: bool,
    /// A log recording can be converted to Rec.709.
    pub log_colors: bool,
    /// Subtitles can be generated from the speech.
    pub speech: bool,
    /// The text of the speech can be shown in a panel.
    pub transcript: bool,
    /// Episodes, intros and the next-episode countdown apply.
    pub series: bool,
    /// The controls hide by themselves during playback.
    pub auto_hide: bool,
    /// Playback can be played and paused.
    pub play_pause: bool,
    /// A seekable timeline is shown.
    pub timeline: bool,
    /// Volume and mute apply.
    pub volume: bool,
    /// Playback speed can be changed.
    pub speed: bool,
    /// An A-B loop can be set.
    pub ab_loop: bool,
    /// The file can be cast to a TV.
    pub cast: bool,
    /// The picture can be zoomed and panned. Which shortcuts apply is `keys`.
    pub zoom_pan: bool,
    /// Slideshow stepping applies.
    pub slideshow: bool,
    /// The sleep timer command and menu apply.
    pub sleep_timer: bool,
    /// The intro and series menu applies.
    pub intro_menu: bool,
    /// The file has a picture of its own with a size (a video or a photo; a cover does not count).
    pub picture: bool,
    /// The engine draws the file with its own picture pipeline (decoded in core, shown by the image view)
    /// instead of mpv's video output.
    pub image_pipeline: bool,
    /// The information panel is offered (a picture or a 3D model: `Player::image_info`).
    pub info: bool,
    /// The photo editor can open the picture (a still of a file, not an animation or a network picture).
    pub edit: bool,
    /// How much of the screen the window takes.
    pub layout: WindowLayout,
    /// Which engine opens and draws the file.
    pub renderer: Renderer,
    /// Which controls the bottom bar shows.
    pub bar: BarSet,
    /// Which shortcut scope applies while the file is open.
    pub keys: KeyScope,
    /// The picture that stands for the file in the recent files, the media session, the remote and the cast.
    pub artwork: Artwork,
    /// How the OS media controls present the file.
    pub session: SessionKind,
    /// How a remembered position applies.
    pub resume: ResumePolicy,
    /// The file goes in the recent files list.
    pub history: bool,
    /// The window can go full screen.
    pub full_screen: bool,
    /// The gear (settings) panel is offered.
    pub gear: bool,
    /// Playing the file keeps the display awake, not only the PC.
    pub display_awake: bool,
}

impl MediaProfile {
    const VIDEO: Self = Self {
        subtitles: true,
        seek_preview: true,
        screenshot: true,
        pip: true,
        frame_step: true,
        click_to_pause: true,
        aspect: true,
        fill_screen: true,
        rotate: true,
        view360: true,
        log_colors: true,
        speech: true,
        transcript: false,
        series: true,
        auto_hide: true,
        play_pause: true,
        timeline: true,
        volume: true,
        speed: true,
        ab_loop: true,
        cast: true,
        zoom_pan: false,
        slideshow: false,
        sleep_timer: true,
        intro_menu: true,
        picture: true,
        image_pipeline: false,
        info: false,
        edit: false,
        layout: WindowLayout::Full,
        renderer: Renderer::Mpv,
        bar: BarSet::Timeline,
        keys: KeyScope::Timed,
        artwork: Artwork::Frame,
        session: SessionKind::Video,
        resume: ResumePolicy::Rules,
        history: true,
        full_screen: true,
        gear: true,
        display_awake: true,
    };

    const AUDIO: Self = Self {
        subtitles: false,
        seek_preview: false,
        screenshot: false,
        pip: false,
        frame_step: false,
        click_to_pause: false,
        aspect: false,
        fill_screen: false,
        rotate: false,
        view360: false,
        log_colors: false,
        speech: false,
        transcript: true,
        series: false,
        auto_hide: false,
        play_pause: true,
        timeline: true,
        volume: true,
        speed: true,
        ab_loop: true,
        cast: true,
        zoom_pan: false,
        slideshow: false,
        sleep_timer: true,
        intro_menu: true,
        picture: false,
        image_pipeline: false,
        info: false,
        edit: false,
        layout: WindowLayout::Compact,
        renderer: Renderer::Mpv,
        bar: BarSet::Compact,
        keys: KeyScope::Timed,
        artwork: Artwork::Cover,
        session: SessionKind::Music,
        resume: ResumePolicy::LongOnly,
        history: true,
        full_screen: false,
        gear: false,
        display_awake: false,
    };

    const IMAGE: Self = Self {
        subtitles: false,
        seek_preview: false,
        screenshot: true,
        pip: false,
        frame_step: false,
        click_to_pause: false,
        aspect: false,
        fill_screen: false,
        rotate: true,
        view360: true,
        log_colors: false,
        speech: false,
        transcript: false,
        series: false,
        auto_hide: true,
        play_pause: false,
        timeline: false,
        volume: false,
        speed: false,
        ab_loop: false,
        cast: false,
        zoom_pan: true,
        slideshow: true,
        sleep_timer: false,
        intro_menu: false,
        picture: true,
        image_pipeline: true,
        info: true,
        edit: true,
        layout: WindowLayout::Full,
        renderer: Renderer::Mpv,
        bar: BarSet::Picture,
        keys: KeyScope::Image,
        artwork: Artwork::Frame,
        session: SessionKind::Picture,
        resume: ResumePolicy::Never,
        history: false,
        full_screen: true,
        gear: true,
        display_awake: true,
    };

    /// A 3D model: no mpv file, no timeline, no sound. Only navigation, information, full screen and
    /// the menu apply; the model controls come from the host (`Player::model`).
    pub(crate) const MODEL: Self = Self {
        subtitles: false,
        seek_preview: false,
        screenshot: false,
        pip: false,
        frame_step: false,
        click_to_pause: false,
        aspect: false,
        fill_screen: false,
        rotate: false,
        view360: false,
        log_colors: false,
        speech: false,
        transcript: false,
        series: false,
        auto_hide: true,
        play_pause: false,
        timeline: false,
        volume: false,
        speed: false,
        ab_loop: false,
        cast: false,
        zoom_pan: false,
        slideshow: false,
        sleep_timer: false,
        intro_menu: false,
        picture: false,
        image_pipeline: false,
        info: true,
        edit: false,
        layout: WindowLayout::Full,
        renderer: Renderer::Model,
        bar: BarSet::Model,
        keys: KeyScope::Model,
        artwork: Artwork::Frame,
        session: SessionKind::Picture,
        resume: ResumePolicy::Never,
        history: true,
        full_screen: true,
        gear: true,
        display_awake: false,
    };

    /// The abilities of a kind of file.
    pub const fn for_kind(kind: MediaKind) -> Self {
        match kind {
            MediaKind::Video => Self::VIDEO,
            MediaKind::Audio => Self::AUDIO,
            MediaKind::Image => Self::IMAGE,
            MediaKind::Model => Self::MODEL,
        }
    }

    /// The abilities of a loaded file from its kind, duration and optional image details.
    pub fn for_parts(kind: MediaKind, duration: f64, image: Option<&ImageDetails>) -> Self {
        let mut profile = Self::for_kind(kind);
        if kind == MediaKind::Image && image.is_some_and(|img| img.animated) {
            profile.play_pause = true;
            profile.click_to_pause = true;
            profile.frame_step = true;
            profile.edit = false;
            if duration > 0.0 {
                profile.timeline = true;
            }
        }
        // Core did not look into the file: it comes from the network, or it is no picture core knows.
        if image.is_some_and(|img| img.format.is_none()) {
            profile.edit = false;
        }
        profile
    }

    /// The abilities of a loaded file.
    pub fn for_info(info: &MediaInfo) -> Self {
        Self::for_parts(info.kind, info.duration, info.image.as_ref())
    }

    /// What the viewer offers for a picture that is open in the photo editor: nothing that changes how the picture is
    /// shown, other than zoom and pan.
    #[must_use]
    pub const fn while_editing(self) -> Self {
        Self {
            rotate: false,
            slideshow: false,
            view360: false,
            fill_screen: false,
            aspect: false,
            cast: false,
            ..self
        }
    }
}

/// The profile while no file is open: the kind rules nothing out, the missing file does.
impl Default for MediaProfile {
    fn default() -> Self {
        Self::VIDEO
    }
}

/// Which media mode a keyboard shortcut applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyScope {
    /// Active in every mode (video, audio, image, model and empty window).
    Any,
    /// Active for video, audio and when no file is open.
    Timed,
    /// Active for pictures (`profile.keys`), flat or shown as a 360 view: the commands of this
    /// scope act on the view when there is one.
    Image,
    /// Active for 3D models (`profile.keys`): orbit, zoom and reset of the model view.
    Model,
}

impl KeyScope {
    /// The active scope for the current player state: the `keys` of the profile of an open file, whether
    /// or not it is shown as a 360 view, `Timed` when no file is open.
    pub const fn for_state(has_media: bool, profile: MediaProfile) -> Self {
        if has_media { profile.keys } else { Self::Timed }
    }

    /// True when a binding in `self` acts while `active` is the current scope.
    pub const fn matches(self, active: Self) -> bool {
        matches!(
            (self, active),
            (Self::Any, _)
                | (Self::Timed, Self::Timed)
                | (Self::Image, Self::Image)
                | (Self::Model, Self::Model)
        )
    }

    /// True when a shortcut of this scope is listed in the shortcuts panel: while a 3D model is open the
    /// `Any` and `Model` ones, otherwise every one but the `Model` ones.
    pub const fn listed(self, model_open: bool) -> bool {
        if model_open {
            matches!(self, Self::Any | Self::Model)
        } else {
            !matches!(self, Self::Model)
        }
    }

    /// True when two binding scopes can both be active at the same time.
    pub const fn overlaps(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Any, _)
                | (_, Self::Any)
                | (Self::Timed, Self::Timed)
                | (Self::Image, Self::Image)
                | (Self::Model, Self::Model)
        )
    }
}

/// What power-management hold playback needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepAwake {
    /// Keep both the PC and the display awake (playing video, playing animation, or running slideshow).
    Display,
    /// Keep the PC awake while allowing the display to turn off (playing audio).
    System,
}

/// What power hold to keep for the current playback state.
///
/// A still image without a running slideshow lets both the display and the PC sleep.
/// A running slideshow or a playing animation keeps both awake, as a playing video does.
/// Playing audio keeps only the system awake.
pub const fn keep_awake(
    has_media: bool,
    profile: MediaProfile,
    paused: bool,
    eof_reached: bool,
    slideshow: bool,
) -> Option<KeepAwake> {
    if !has_media {
        return None;
    }
    if slideshow && profile.slideshow {
        return Some(KeepAwake::Display);
    }
    if !profile.play_pause || paused || eof_reached {
        return None;
    }
    if profile.display_awake {
        Some(KeepAwake::Display)
    } else {
        Some(KeepAwake::System)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::Projection;
    use crate::image::ImageFormat;

    fn image_info(animated: bool, duration: f64) -> MediaInfo {
        MediaInfo {
            path: "a.gif".into(),
            duration,
            title: None,
            kind: MediaKind::Image,
            artist: None,
            album: None,
            video_width: 640,
            video_height: 480,
            video_rotation: 0,
            tracks: Vec::new(),
            chapters: Vec::new(),
            resume_position: None,
            projection: Projection::flat(),
            insta360_missing_twin: false,
            insta360_missing_lens: false,
            insta360_preview: false,
            image: Some(ImageDetails {
                format: Some(ImageFormat::Gif),
                animated,
                frame_count: animated.then_some(10),
                loop_count: animated.then_some(0),
                converted: false,
                motion: false,
                hdr: false,
            }),
            model: None,
            loaded_at: Instant::now(),
        }
    }

    #[test]
    fn a_video_offers_video_and_transport_abilities() {
        let p = MediaProfile::for_kind(MediaKind::Video);
        assert!(p.subtitles && p.speech && p.series);
        assert!(p.seek_preview && p.screenshot && p.pip && p.frame_step && p.click_to_pause);
        assert!(p.aspect && p.fill_screen && p.rotate && p.view360 && p.auto_hide);
        assert!(p.play_pause && p.timeline && p.volume && p.speed && p.ab_loop && p.cast);
        assert!(!p.zoom_pan && !p.slideshow);
        assert!(p.sleep_timer && p.intro_menu);
    }

    #[test]
    fn only_audio_has_a_transcript() {
        for (kind, expected) in [
            (MediaKind::Video, false),
            (MediaKind::Audio, true),
            (MediaKind::Image, false),
            (MediaKind::Model, false),
        ] {
            assert_eq!(
                MediaProfile::for_kind(kind).transcript,
                expected,
                "{kind:?}"
            );
        }
        let audio = MediaProfile::for_kind(MediaKind::Audio);
        assert!(!audio.speech && !audio.subtitles);
    }

    #[test]
    fn audio_offers_transport_only() {
        let p = MediaProfile::for_kind(MediaKind::Audio);
        assert!(!p.subtitles && !p.speech && !p.series);
        assert!(!p.seek_preview && !p.screenshot && !p.pip && !p.frame_step && !p.click_to_pause);
        assert!(!p.aspect && !p.fill_screen && !p.rotate && !p.view360 && !p.auto_hide);
        assert!(p.play_pause && p.timeline && p.volume && p.speed && p.ab_loop && p.cast);
        assert!(!p.zoom_pan && !p.slideshow);
        assert!(p.sleep_timer && p.intro_menu);
    }

    #[test]
    fn still_and_animated_images_have_their_own_rows() {
        let still = MediaProfile::for_info(&image_info(false, 0.0));
        assert_eq!(still, MediaProfile::for_kind(MediaKind::Image));
        assert!(
            still.rotate
                && still.view360
                && still.screenshot
                && still.auto_hide
                && still.zoom_pan
                && still.slideshow
        );
        assert!(
            !still.subtitles
                && !still.seek_preview
                && !still.pip
                && !still.frame_step
                && !still.click_to_pause
                && !still.aspect
                && !still.fill_screen
                && !still.speech
                && !still.series
                && !still.play_pause
                && !still.timeline
                && !still.volume
                && !still.speed
                && !still.ab_loop
                && !still.cast
                && !still.sleep_timer
                && !still.intro_menu
        );

        let short_anim = MediaProfile::for_info(&image_info(true, 0.0));
        assert!(short_anim.play_pause && short_anim.click_to_pause && short_anim.frame_step);
        assert!(!short_anim.timeline && !short_anim.volume && !short_anim.speed);

        let long_anim = MediaProfile::for_info(&image_info(true, 12.0));
        assert!(
            long_anim.play_pause
                && long_anim.click_to_pause
                && long_anim.frame_step
                && long_anim.timeline
        );
        assert!(!long_anim.volume && !long_anim.speed && !long_anim.cast);
        assert!(!long_anim.sleep_timer && !long_anim.intro_menu);
    }

    #[test]
    fn an_empty_window_rules_nothing_out() {
        assert_eq!(
            MediaProfile::default(),
            MediaProfile::for_kind(MediaKind::Video)
        );
    }

    #[test]
    fn key_scope_follows_the_profile_only() {
        let video = MediaProfile::for_kind(MediaKind::Video);
        let audio = MediaProfile::for_kind(MediaKind::Audio);
        let still = MediaProfile::for_kind(MediaKind::Image);
        let anim = MediaProfile::for_parts(
            MediaKind::Image,
            12.0,
            Some(&ImageDetails {
                format: Some(ImageFormat::Gif),
                animated: true,
                frame_count: Some(10),
                loop_count: Some(0),
                converted: false,
                motion: false,
                hdr: false,
            }),
        );

        assert_eq!(KeyScope::for_state(false, still), KeyScope::Timed);
        assert_eq!(KeyScope::for_state(true, video), KeyScope::Timed);
        assert_eq!(KeyScope::for_state(true, audio), KeyScope::Timed);
        // A picture is a picture also when it is shown as a 360 view: the state of the view does
        // not enter the rule.
        assert_eq!(KeyScope::for_state(true, still), KeyScope::Image);
        assert_eq!(KeyScope::for_state(true, anim), KeyScope::Image);

        assert!(KeyScope::Any.matches(KeyScope::Timed));
        assert!(KeyScope::Any.matches(KeyScope::Image));
        assert!(KeyScope::Timed.matches(KeyScope::Timed));
        assert!(!KeyScope::Timed.matches(KeyScope::Image));
        assert!(KeyScope::Image.matches(KeyScope::Image));
        assert!(!KeyScope::Image.matches(KeyScope::Timed));

        assert!(KeyScope::Any.overlaps(KeyScope::Timed));
        assert!(KeyScope::Any.overlaps(KeyScope::Image));
        assert!(!KeyScope::Timed.overlaps(KeyScope::Image));
        assert!(!KeyScope::Image.overlaps(KeyScope::Timed));
        assert!(KeyScope::Timed.overlaps(KeyScope::Timed));
        assert!(KeyScope::Image.overlaps(KeyScope::Image));
    }

    #[test]
    fn keep_awake_lets_still_images_sleep_and_keeps_slideshows_and_animations_awake() {
        let video = MediaProfile::for_kind(MediaKind::Video);
        let audio = MediaProfile::for_kind(MediaKind::Audio);
        let still = MediaProfile::for_kind(MediaKind::Image);
        let anim = MediaProfile::for_parts(
            MediaKind::Image,
            0.0,
            Some(&ImageDetails {
                format: Some(ImageFormat::Gif),
                animated: true,
                frame_count: Some(4),
                loop_count: Some(0),
                converted: false,
                motion: false,
                hdr: false,
            }),
        );

        // No media open -> never hold.
        assert_eq!(keep_awake(false, video, false, false, false), None);
        assert_eq!(keep_awake(false, still, false, false, true), None);

        // Video and audio.
        assert_eq!(
            keep_awake(true, video, false, false, false),
            Some(KeepAwake::Display)
        );
        assert_eq!(keep_awake(true, video, true, false, false), None);
        assert_eq!(keep_awake(true, video, false, true, false), None);
        assert_eq!(
            keep_awake(true, audio, false, false, false),
            Some(KeepAwake::System)
        );
        assert_eq!(keep_awake(true, audio, true, false, false), None);
        assert_eq!(keep_awake(true, audio, false, true, false), None);

        // Still image without slideshow -> display and PC may sleep.
        assert_eq!(keep_awake(true, still, false, false, false), None);
        assert_eq!(keep_awake(true, still, true, false, false), None);

        // Still image with slideshow -> keeps display and PC awake.
        assert_eq!(
            keep_awake(true, still, false, false, true),
            Some(KeepAwake::Display)
        );

        // Animated image: playing keeps display awake, paused/EOF sleeps unless slideshow runs.
        assert_eq!(
            keep_awake(true, anim, false, false, false),
            Some(KeepAwake::Display)
        );
        assert_eq!(keep_awake(true, anim, true, false, false), None);
        assert_eq!(keep_awake(true, anim, false, true, false), None);
        assert_eq!(
            keep_awake(true, anim, true, false, true),
            Some(KeepAwake::Display)
        );
        assert_eq!(
            keep_awake(true, anim, false, true, true),
            Some(KeepAwake::Display)
        );
    }

    #[test]
    fn the_kind_bound_fields_of_every_kind() {
        let video = MediaProfile::for_kind(MediaKind::Video);
        assert_eq!(video.layout, WindowLayout::Full);
        assert_eq!(video.bar, BarSet::Timeline);
        assert_eq!(video.keys, KeyScope::Timed);
        assert_eq!(video.artwork, Artwork::Frame);
        assert_eq!(video.session, SessionKind::Video);
        assert_eq!(video.resume, ResumePolicy::Rules);
        assert!(video.picture && !video.image_pipeline && !video.info && !video.edit);
        assert!(video.history && video.full_screen && video.gear && video.display_awake);

        let audio = MediaProfile::for_kind(MediaKind::Audio);
        assert_eq!(audio.layout, WindowLayout::Compact);
        assert_eq!(audio.bar, BarSet::Compact);
        assert_eq!(audio.keys, KeyScope::Timed);
        assert_eq!(audio.artwork, Artwork::Cover);
        assert_eq!(audio.session, SessionKind::Music);
        assert_eq!(audio.resume, ResumePolicy::LongOnly);
        assert!(!audio.picture && !audio.image_pipeline && !audio.info && !audio.edit);
        assert!(audio.history && !audio.full_screen && !audio.gear && !audio.display_awake);

        let image = MediaProfile::for_kind(MediaKind::Image);
        assert_eq!(image.layout, WindowLayout::Full);
        assert_eq!(image.bar, BarSet::Picture);
        assert_eq!(image.keys, KeyScope::Image);
        assert_eq!(image.artwork, Artwork::Frame);
        assert_eq!(image.session, SessionKind::Picture);
        assert_eq!(image.resume, ResumePolicy::Never);
        assert!(image.picture && image.image_pipeline && image.info && image.edit);
        assert!(!image.history && image.full_screen && image.gear && image.display_awake);
    }

    #[test]
    fn the_compact_bar_shows_only_in_a_framed_window() {
        assert_eq!(BarSet::Compact.shown(true), BarSet::Compact);
        assert_eq!(BarSet::Compact.shown(false), BarSet::Timeline);
        assert_eq!(BarSet::Timeline.shown(true), BarSet::Timeline);
        assert_eq!(BarSet::Timeline.shown(false), BarSet::Timeline);
        assert_eq!(BarSet::Picture.shown(true), BarSet::Picture);
        assert_eq!(BarSet::Picture.shown(false), BarSet::Picture);
    }

    #[test]
    fn only_a_still_picture_core_has_read_is_edited() {
        let still = image_info(false, 0.0);
        assert!(MediaProfile::for_info(&still).edit);
        assert!(!MediaProfile::for_info(&image_info(true, 0.0)).edit);
        let unread = ImageDetails {
            format: None,
            ..still.image.unwrap()
        };
        assert!(!MediaProfile::for_parts(MediaKind::Image, 0.0, Some(&unread)).edit);
    }

    #[test]
    fn an_animation_keeps_the_kind_bound_fields_of_a_picture() {
        let still = MediaProfile::for_kind(MediaKind::Image);
        let anim = MediaProfile::for_info(&image_info(true, 12.0));
        assert_eq!(
            (anim.layout, anim.bar, anim.keys, anim.artwork, anim.session),
            (
                still.layout,
                still.bar,
                still.keys,
                still.artwork,
                still.session
            )
        );
        assert_eq!((anim.resume, anim.history), (still.resume, still.history));
    }

    #[test]
    fn key_scope_is_the_profile_keys_only_while_a_file_is_open() {
        for kind in MediaKind::ALL {
            let mut profile = MediaProfile::for_kind(kind);
            assert_eq!(KeyScope::for_state(true, profile), profile.keys);
            assert_eq!(KeyScope::for_state(false, profile), KeyScope::Timed);
            // `zoom_pan` only says the picture can be zoomed.
            profile.zoom_pan = !profile.zoom_pan;
            assert_eq!(KeyScope::for_state(true, profile), profile.keys);
        }
    }

    #[test]
    fn a_model_is_drawn_by_the_host_and_offers_almost_nothing_of_mpv() {
        let model = MediaProfile::for_kind(MediaKind::Model);
        assert_eq!(model.renderer, Renderer::Model);
        for kind in [MediaKind::Video, MediaKind::Audio, MediaKind::Image] {
            assert_eq!(MediaProfile::for_kind(kind).renderer, Renderer::Mpv);
        }
        assert_eq!(model.layout, WindowLayout::Full);
        assert_eq!(model.bar, BarSet::Model);
        assert_eq!(model.keys, KeyScope::Model);
        assert_eq!(model.artwork, Artwork::Frame);
        assert_eq!(model.session, SessionKind::Picture);
        assert_eq!(model.resume, ResumePolicy::Never);
        assert!(model.history && model.full_screen && model.auto_hide);
        assert!(model.gear && !model.display_awake && !model.picture && !model.image_pipeline);
        assert!(model.info && !model.edit);
        assert!(
            !model.subtitles
                && !model.seek_preview
                && !model.screenshot
                && !model.pip
                && !model.frame_step
                && !model.click_to_pause
                && !model.aspect
                && !model.fill_screen
                && !model.rotate
                && !model.view360
                && !model.log_colors
                && !model.speech
                && !model.series
                && !model.play_pause
                && !model.timeline
                && !model.volume
                && !model.speed
                && !model.ab_loop
                && !model.cast
                && !model.zoom_pan
                && !model.slideshow
                && !model.sleep_timer
                && !model.intro_menu
        );
        // Nothing keeps the PC awake for a model, and the model bar is never swapped for another.
        assert_eq!(keep_awake(true, model, false, false, false), None);
        assert_eq!(BarSet::Model.shown(true), BarSet::Model);
        assert_eq!(BarSet::Model.shown(false), BarSet::Model);
    }

    #[test]
    fn the_model_scope_acts_only_on_a_model() {
        assert!(KeyScope::Model.matches(KeyScope::Model));
        assert!(!KeyScope::Model.matches(KeyScope::Timed));
        assert!(!KeyScope::Model.matches(KeyScope::Image));
        assert!(!KeyScope::Timed.matches(KeyScope::Model));
        assert!(!KeyScope::Image.matches(KeyScope::Model));
        assert!(KeyScope::Any.matches(KeyScope::Model));
        assert!(KeyScope::Any.overlaps(KeyScope::Model) && KeyScope::Model.overlaps(KeyScope::Any));
        assert!(KeyScope::Model.overlaps(KeyScope::Model));
        assert!(!KeyScope::Model.overlaps(KeyScope::Timed));
        assert!(!KeyScope::Image.overlaps(KeyScope::Model));
        let model = MediaProfile::for_kind(MediaKind::Model);
        assert_eq!(KeyScope::for_state(true, model), KeyScope::Model);
        assert_eq!(KeyScope::for_state(false, model), KeyScope::Timed);
    }

    #[test]
    fn an_open_editor_leaves_only_zoom_and_pan_of_the_viewer() {
        let image = MediaProfile::for_kind(MediaKind::Image);
        let editing = image.while_editing();
        assert!(!editing.rotate && !editing.slideshow && !editing.view360);
        assert!(!editing.fill_screen && !editing.aspect && !editing.cast);
        let rest = MediaProfile {
            rotate: image.rotate,
            slideshow: image.slideshow,
            view360: image.view360,
            fill_screen: image.fill_screen,
            aspect: image.aspect,
            cast: image.cast,
            ..editing
        };
        assert_eq!(rest, image, "the rest stays");
    }
}
