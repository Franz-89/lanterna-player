//! The value tables and labels of the settings rows: choices, language lists and the detail text lines.

use super::*;
use lanterna_core::media::tracks::{apply_preferred_language, preferred_language_options};

// ---------------------------------------------------------------------------- value tables

/// Languages offered for the audio and subtitle preferences (ISO 639-1 codes); their names come
/// from the interface language.
pub use lanterna_core::media::tracks::PREFERRED_LANGUAGES as LANGUAGES;
/// The choices of the model for generated subtitles, in display order.
pub const SPEECH_MODELS: [(ModelChoice, i18n::Key); 3] = [
    (ModelChoice::Auto, i18n::Key::SpeechModelAuto),
    (ModelChoice::Accurate, i18n::Key::SpeechModelAccurate),
    (ModelChoice::Fast, i18n::Key::SpeechModelFast),
];
/// The choices of the translation model, in display order.
pub const TRANSLATION_MODELS: [(TranslationChoice, i18n::Key); 3] = [
    (TranslationChoice::Auto, i18n::Key::TranslationModelAuto),
    (TranslationChoice::Light, i18n::Key::TranslationModelLight),
    (
        TranslationChoice::Accurate,
        i18n::Key::TranslationModelAccurate,
    ),
];
/// Height of one line of a detail text and the gap above it, in dip.
pub const DETAIL_LINE_H: f32 = 17.0;
pub const DETAIL_GAP: f32 = 6.0;
/// How many characters of a detail line fit the width of the panel.
pub(super) const DETAIL_CHARS: usize = 46;

/// The lines a detail text takes: each of its own lines, wrapped to the width of the panel.
pub fn detail_lines(detail: &str) -> usize {
    detail
        .lines()
        .map(|l| l.chars().count().div_ceil(DETAIL_CHARS).max(1))
        .sum::<usize>()
        .max(1)
}
pub const SEEK_STEPS: [u32; 2] = [5, 10];
pub const VOLUME_STEPS: [u32; 3] = [2, 5, 10];
/// The slideshow intervals the settings offer, in seconds.
pub const SLIDESHOW_INTERVALS: [u32; 7] = [2, 3, 5, 10, 20, 30, 60];

/// The choices for the slideshow interval (seconds) and the index of `current`. A value that is
/// not on the list is included in its sorted place and shown as it is.
pub fn slideshow_interval_values(current: u32) -> (Vec<u32>, usize) {
    let mut values = SLIDESHOW_INTERVALS.to_vec();
    if let Some(index) = values.iter().position(|&v| v == current) {
        (values, index)
    } else {
        let at = values.partition_point(|&v| v < current);
        values.insert(at, current);
        (values, at)
    }
}

/// The labels of the slideshow interval choices and the index of `current`.
pub fn slideshow_interval_options(current: u32) -> (Vec<String>, usize) {
    let (values, selected) = slideshow_interval_values(current);
    (values.into_iter().map(i18n::seek_step).collect(), selected)
}
/// The choices of the skip-intro row, in display order.
pub(super) const SKIP_MODES: [(lanterna_core::SkipMode, i18n::Key); 3] = [
    (lanterna_core::SkipMode::Ask, i18n::Key::SkipModeAsk),
    (lanterna_core::SkipMode::Auto, i18n::Key::SkipModeAuto),
    (lanterna_core::SkipMode::Never, i18n::Key::SkipModeNever),
];
/// The quality choices of casting to a TV, in the order the row shows them.
pub(super) const CAST_QUALITIES: [(Quality, i18n::Key); 4] = [
    (Quality::Auto, i18n::Key::CastQualityAuto),
    (Quality::P1080, i18n::Key::CastQuality1080),
    (Quality::P720, i18n::Key::CastQuality720),
    (Quality::P2160, i18n::Key::CastQuality2160),
];
/// The window-size choices, in the order of the stepper.
pub(super) const WINDOW_SIZES: [WindowSize; 4] = [
    WindowSize::Half,
    WindowSize::Original,
    WindowSize::Double,
    WindowSize::Custom,
];

pub(super) fn window_size_label(size: WindowSize) -> &'static str {
    match size {
        WindowSize::Half => i18n::window_size_half(),
        WindowSize::Original => i18n::window_size_original(),
        WindowSize::Double => i18n::window_size_double(),
        WindowSize::Custom => i18n::window_size_custom(),
    }
}

pub(super) const MODES: [SubtitleMode; 3] =
    [SubtitleMode::Auto, SubtitleMode::Always, SubtitleMode::Off];

/// Choices of a language row (the languages, then "Nessuna") and the one matching `current`
/// (the first preferred language). An unknown current language is listed first.
pub fn language_options(current: Option<&str>) -> (Vec<String>, usize) {
    let core = preferred_language_options(current);
    let mut options: Vec<String> = core
        .codes
        .iter()
        .map(|c| i18n::language_name(c).map_or_else(|| c.to_uppercase(), str::to_string))
        .collect();
    options.push(i18n::no_language().to_string());
    (options, core.selected)
}

/// Preferred-language list after choosing option `index` of a row built by [`language_options`]
/// for `list`: the choice goes first, the other entries stay as fall-backs.
pub fn language_choice(list: &[String], index: usize) -> Vec<String> {
    apply_preferred_language(list, index)
}

/// Choices of the interface-language row (Automatic, then every language in its own name) and
/// the one matching `current`. A stored language that matches nothing shows as Automatic.
pub fn ui_language_options(current: Option<&str>) -> (Vec<String>, usize) {
    let mut options = vec![i18n::setting_ui_language_auto().to_string()];
    options.extend(
        i18n::UI_LANGUAGES
            .iter()
            .map(|(_, name)| (*name).to_string()),
    );
    let selected = current
        .and_then(i18n::match_language)
        .and_then(|lang| i18n::UI_LANGUAGES.iter().position(|(l, _)| *l == lang))
        .map_or(0, |i| i + 1);
    (options, selected)
}
