//! What the player offers for each kind of file. The apps ask for a named ability here instead of comparing kinds,
//! so a new kind of media is one more row in this table.

use crate::engine::player::MediaInfo;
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
    /// Subtitles can be generated from the speech.
    pub speech: bool,
    /// Episodes, intros and the next-episode countdown apply.
    pub series: bool,
    /// The controls hide by themselves during playback.
    pub auto_hide: bool,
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
        speech: true,
        series: true,
        auto_hide: true,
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
        speech: false,
        series: false,
        auto_hide: false,
    };

    /// The abilities of a kind of file.
    pub const fn for_kind(kind: MediaKind) -> Self {
        match kind {
            MediaKind::Video => Self::VIDEO,
            MediaKind::Audio => Self::AUDIO,
        }
    }

    /// The abilities of a loaded file.
    pub fn for_info(info: &MediaInfo) -> Self {
        Self::for_kind(info.kind)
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
    use super::*;

    #[test]
    fn a_video_offers_everything() {
        let p = MediaProfile::for_kind(MediaKind::Video);
        assert!(p.subtitles && p.speech && p.series);
        assert!(p.seek_preview && p.screenshot && p.pip && p.frame_step && p.click_to_pause);
        assert!(p.aspect && p.fill_screen && p.rotate && p.view360 && p.auto_hide);
    }

    #[test]
    fn audio_offers_nothing_that_needs_a_picture() {
        let p = MediaProfile::for_kind(MediaKind::Audio);
        assert!(!p.subtitles && !p.speech && !p.series);
        assert!(!p.seek_preview && !p.screenshot && !p.pip && !p.frame_step && !p.click_to_pause);
        assert!(!p.aspect && !p.fill_screen && !p.rotate && !p.view360 && !p.auto_hide);
    }

    #[test]
    fn an_empty_window_rules_nothing_out() {
        assert_eq!(
            MediaProfile::default(),
            MediaProfile::for_kind(MediaKind::Video)
        );
    }
}
