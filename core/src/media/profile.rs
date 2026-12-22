//! What the player offers for each kind of file. The apps ask for a named ability here instead of comparing kinds,
//! so a new kind of media is one more row in this table.

use crate::engine::player::{ImageDetails, MediaInfo};
use crate::media::formats::MediaKind;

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
    /// The picture can be zoomed and panned.
    pub zoom_pan: bool,
    /// Slideshow stepping applies.
    pub slideshow: bool,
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
    };

    /// The abilities of a kind of file.
    pub const fn for_kind(kind: MediaKind) -> Self {
        match kind {
            MediaKind::Video => Self::VIDEO,
            MediaKind::Audio => Self::AUDIO,
            MediaKind::Image => Self::IMAGE,
        }
    }

    /// The abilities of a loaded file from its kind, duration and optional image details.
    pub fn for_parts(kind: MediaKind, duration: f64, image: Option<&ImageDetails>) -> Self {
        let mut profile = Self::for_kind(kind);
        if kind == MediaKind::Image && image.is_some_and(|img| img.animated) {
            profile.play_pause = true;
            profile.click_to_pause = true;
            profile.frame_step = true;
            if duration > 0.0 {
                profile.timeline = true;
            }
        }
        profile
    }

    /// The abilities of a loaded file.
    pub fn for_info(info: &MediaInfo) -> Self {
        Self::for_parts(info.kind, info.duration, info.image.as_ref())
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
    /// Active in every mode (video, audio, image and empty window).
    Any,
    /// Active for video, audio and when no file is open.
    Timed,
    /// Active for pictures (`profile.zoom_pan`), flat or shown as a 360 view: the commands of this
    /// scope act on the view when there is one.
    Image,
}

impl KeyScope {
    /// The active scope for the current player state: `Image` when an open file is a picture
    /// (`zoom_pan`), whether or not it is shown as a 360 view, `Timed` otherwise (including when no
    /// file is open).
    pub const fn for_state(has_media: bool, profile: MediaProfile) -> Self {
        if has_media && profile.zoom_pan {
            Self::Image
        } else {
            Self::Timed
        }
    }

    /// True when a binding in `self` acts while `active` is the current scope.
    pub const fn matches(self, active: Self) -> bool {
        matches!(
            (self, active),
            (Self::Any, _) | (Self::Timed, Self::Timed) | (Self::Image, Self::Image)
        )
    }

    /// True when two binding scopes can both be active at the same time.
    pub const fn overlaps(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Any, _)
                | (_, Self::Any)
                | (Self::Timed, Self::Timed)
                | (Self::Image, Self::Image)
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
    if profile.screenshot {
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
    }

    #[test]
    fn audio_offers_transport_only() {
        let p = MediaProfile::for_kind(MediaKind::Audio);
        assert!(!p.subtitles && !p.speech && !p.series);
        assert!(!p.seek_preview && !p.screenshot && !p.pip && !p.frame_step && !p.click_to_pause);
        assert!(!p.aspect && !p.fill_screen && !p.rotate && !p.view360 && !p.auto_hide);
        assert!(p.play_pause && p.timeline && p.volume && p.speed && p.ab_loop && p.cast);
        assert!(!p.zoom_pan && !p.slideshow);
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
}
