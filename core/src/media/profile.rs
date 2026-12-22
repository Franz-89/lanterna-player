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
}
