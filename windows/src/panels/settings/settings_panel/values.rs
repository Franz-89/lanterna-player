//! The value tables behind the settings rows (languages, steps, modes, qualities).

use crate::strings::{self, Key};
use lanterna_core::cast::Quality;
use lanterna_core::media::tracks::{apply_preferred_language, preferred_language_options};
use lanterna_core::settings::WindowSize;
use lanterna_core::speech::{ModelChoice, TranslationChoice};
use lanterna_core::{SkipMode, SubtitleMode};
pub use lanterna_kit::strings::UI_LANGUAGES;

pub(crate) fn ui_language_index(setting: Option<&str>) -> usize {
    setting
        .and_then(strings::match_language)
        .and_then(|lang| UI_LANGUAGES.iter().position(|(choice, _)| *choice == lang))
        .map_or(0, |index| index + 1)
}

/// Languages offered for the audio and subtitle preferences, with their ISO 639-1 codes.
pub use lanterna_core::media::tracks::PREFERRED_LANGUAGES as LANGUAGES;

pub const SEEK_STEPS: [u32; 2] = [5, 10];

pub const VOLUME_STEPS: [u32; 3] = [2, 5, 10];

pub const SLIDESHOW_INTERVALS: [u32; 7] = [2, 3, 5, 10, 20, 30, 60];

/// Choices for the slideshow interval (seconds) and the index of `current`. An unlisted value is
/// included in sorted order and shown as is.
pub fn slideshow_interval_values(current: u32) -> (Vec<u32>, usize) {
    let mut values = SLIDESHOW_INTERVALS.to_vec();
    if let Some(index) = values.iter().position(|&v| v == current) {
        (values, index)
    } else {
        let pos = values.partition_point(|&v| v < current);
        values.insert(pos, current);
        (values, pos)
    }
}

pub fn slideshow_interval_options(current: u32) -> (Vec<String>, usize) {
    let (values, selected) = slideshow_interval_values(current);
    let options = values.into_iter().map(strings::seek_step).collect();
    (options, selected)
}

pub(crate) const MODES: [SubtitleMode; 3] =
    [SubtitleMode::Auto, SubtitleMode::Always, SubtitleMode::Off];

/// The choices of the skip-intro row, in display order.
pub(crate) const SKIP_MODES: [(SkipMode, Key); 3] = [
    (SkipMode::Ask, Key::SkipModeAsk),
    (SkipMode::Auto, Key::SkipModeAuto),
    (SkipMode::Never, Key::SkipModeNever),
];

type WindowSizeLabel = fn() -> &'static str;

pub(crate) const WINDOW_SIZES: [(WindowSize, WindowSizeLabel); 4] = [
    (WindowSize::Half, strings::window_size_half),
    (WindowSize::Original, strings::window_size_original),
    (WindowSize::Double, strings::window_size_double),
    (WindowSize::Custom, strings::window_size_custom),
];

/// The choices of the model for generated subtitles, in display order.
pub const SPEECH_MODELS: [(ModelChoice, Key); 3] = [
    (ModelChoice::Auto, Key::SpeechModelAuto),
    (ModelChoice::Accurate, Key::SpeechModelAccurate),
    (ModelChoice::Fast, Key::SpeechModelFast),
];

/// The choices of the local translation model, in display order.
pub const TRANSLATION_MODELS: [(TranslationChoice, Key); 3] = [
    (TranslationChoice::Auto, Key::TranslationModelAuto),
    (TranslationChoice::Light, Key::TranslationModelLight),
    (TranslationChoice::Accurate, Key::TranslationModelAccurate),
];

pub(crate) const CAST_QUALITIES: [(Quality, Key); 4] = [
    (Quality::Auto, Key::CastQualityAuto),
    (Quality::P1080, Key::CastQuality1080),
    (Quality::P720, Key::CastQuality720),
    (Quality::P2160, Key::CastQuality2160),
];

/// Choices of a language row (the languages, then the option for no preference) and the one matching `current`
/// (the first preferred language). An unknown current language is listed first.
pub fn language_options(current: Option<&str>) -> (Vec<String>, usize) {
    let core = preferred_language_options(current);
    let mut options: Vec<String> = core
        .codes
        .iter()
        .map(|code| {
            strings::language_name(code).map_or_else(|| code.to_uppercase(), str::to_string)
        })
        .collect();
    options.push(strings::no_language().to_string());
    (options, core.selected)
}

/// Preferred-language list after choosing option `index` of a row built by [`language_options`]
/// for `list`: the choice goes first, the other entries stay as fall-backs.
pub fn language_choice(list: &[String], index: usize) -> Vec<String> {
    apply_preferred_language(list, index)
}
