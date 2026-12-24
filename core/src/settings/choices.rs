//! The values and the choices the settings and the menus offer, in display order, so the three apps
//! show the same lists and none can offer a value another would not accept.

use super::{SkipMode, SubtitleMode, WindowSize};
use crate::cast::Quality;
use crate::speech::{ModelChoice, TranslationChoice};

/// Seconds the arrow keys and the seek step row offer for one skip.
pub const SEEK_STEPS: [u32; 2] = [5, 10];

/// Percent the volume step row offers.
pub const VOLUME_STEPS: [u32; 3] = [2, 5, 10];

/// Seconds a picture stays in a slideshow, as the settings and the gear panel list them.
pub const SLIDESHOW_INTERVALS: [u32; 7] = [2, 3, 5, 10, 20, 30, 60];

/// Files the Recent menu lists.
pub const RECENT_MENU_LIMIT: usize = 10;

/// Milliseconds one press of the subtitle delay keys moves the subtitles.
pub const DELAY_STEP_SUB_MS: i64 = 100;

/// Milliseconds one press of the audio delay keys moves the sound (smaller: headphones and speakers
/// with their own lag need fine steps).
pub const DELAY_STEP_AUDIO_MS: i64 = 50;

/// The slideshow interval choices and the index of `current`. A value that is not on the list is
/// included in its sorted place and shown as it is.
pub fn slideshow_choices(current: u32) -> (Vec<u32>, usize) {
    let mut values = SLIDESHOW_INTERVALS.to_vec();
    if let Some(index) = values.iter().position(|&value| value == current) {
        return (values, index);
    }
    let at = values.partition_point(|&value| value < current);
    values.insert(at, current);
    (values, at)
}

/// The subtitle mode choices, in display order.
pub const SUBTITLE_MODES: [SubtitleMode; 3] =
    [SubtitleMode::Auto, SubtitleMode::Always, SubtitleMode::Off];

/// The skip-intro choices, in display order.
pub const SKIP_MODES: [SkipMode; 3] = [SkipMode::Ask, SkipMode::Auto, SkipMode::Never];

/// The window-size choices, in display order.
pub const WINDOW_SIZES: [WindowSize; 4] = [
    WindowSize::Half,
    WindowSize::Original,
    WindowSize::Double,
    WindowSize::Custom,
];

/// The cast quality choices, in display order.
pub const CAST_QUALITIES: [Quality; 4] =
    [Quality::Auto, Quality::P1080, Quality::P720, Quality::P2160];

/// The speech model choices, in display order.
pub const SPEECH_MODELS: [ModelChoice; 3] =
    [ModelChoice::Auto, ModelChoice::Accurate, ModelChoice::Fast];

/// The translation model choices, in display order.
pub const TRANSLATION_MODELS: [TranslationChoice; 3] = [
    TranslationChoice::Auto,
    TranslationChoice::Light,
    TranslationChoice::Accurate,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slideshow_value_off_the_list_takes_its_sorted_place() {
        assert_eq!(slideshow_choices(5), (SLIDESHOW_INTERVALS.to_vec(), 2));
        let (values, index) = slideshow_choices(15);
        assert_eq!(values, vec![2, 3, 5, 10, 15, 20, 30, 60]);
        assert_eq!(index, 4);
        assert_eq!(slideshow_choices(1).1, 0);
        let (values, index) = slideshow_choices(120);
        assert_eq!((values.last().copied(), index), (Some(120), 7));
    }

    #[test]
    fn every_enum_value_is_offered_once() {
        assert_eq!(SKIP_MODES.len(), 3);
        assert!(WINDOW_SIZES.contains(&WindowSize::Custom));
        assert!(CAST_QUALITIES.contains(&Quality::P2160));
        assert!(SPEECH_MODELS.contains(&ModelChoice::Fast));
        assert!(TRANSLATION_MODELS.contains(&TranslationChoice::Accurate));
        assert!(SUBTITLE_MODES.contains(&SubtitleMode::Off));
    }
}
