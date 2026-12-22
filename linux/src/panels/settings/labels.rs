//! The value tables and labels of the settings rows: choices, language lists and the detail text lines.

use super::*;
use lanterna_core::media::tracks::{apply_preferred_language, preferred_language_options};
use lanterna_core::settings::choices;
use std::sync::LazyLock;

// ---------------------------------------------------------------------------- value tables

/// Languages offered for the audio and subtitle preferences (ISO 639-1 codes); their names come
/// from the interface language.
pub use lanterna_core::media::tracks::PREFERRED_LANGUAGES as LANGUAGES;
/// The text key of a speech model choice. A new variant does not compile until it has one.
fn speech_model_key(model: ModelChoice) -> i18n::Key {
    match model {
        ModelChoice::Auto => i18n::Key::SpeechModelAuto,
        ModelChoice::Accurate => i18n::Key::SpeechModelAccurate,
        ModelChoice::Fast => i18n::Key::SpeechModelFast,
    }
}
fn translation_model_key(model: TranslationChoice) -> i18n::Key {
    match model {
        TranslationChoice::Auto => i18n::Key::TranslationModelAuto,
        TranslationChoice::Light => i18n::Key::TranslationModelLight,
        TranslationChoice::Accurate => i18n::Key::TranslationModelAccurate,
    }
}
fn skip_mode_key(mode: lanterna_core::SkipMode) -> i18n::Key {
    match mode {
        lanterna_core::SkipMode::Ask => i18n::Key::SkipModeAsk,
        lanterna_core::SkipMode::Auto => i18n::Key::SkipModeAuto,
        lanterna_core::SkipMode::Never => i18n::Key::SkipModeNever,
    }
}
fn cast_quality_key(quality: Quality) -> i18n::Key {
    match quality {
        Quality::Auto => i18n::Key::CastQualityAuto,
        Quality::P1080 => i18n::Key::CastQuality1080,
        Quality::P720 => i18n::Key::CastQuality720,
        Quality::P2160 => i18n::Key::CastQuality2160,
    }
}
/// The choices of the model for generated subtitles, in the display order of the core list.
pub static SPEECH_MODELS: LazyLock<[(ModelChoice, i18n::Key); 3]> =
    LazyLock::new(|| choices::SPEECH_MODELS.map(|model| (model, speech_model_key(model))));
/// The choices of the translation model, in display order.
pub static TRANSLATION_MODELS: LazyLock<[(TranslationChoice, i18n::Key); 3]> =
    LazyLock::new(|| {
        choices::TRANSLATION_MODELS.map(|model| (model, translation_model_key(model)))
    });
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
pub use lanterna_core::settings::choices::{
    SEEK_STEPS, VOLUME_STEPS, slideshow_choices as slideshow_interval_values,
};

/// The labels of the slideshow interval choices and the index of `current`.
pub fn slideshow_interval_options(current: u32) -> (Vec<String>, usize) {
    let (values, selected) = slideshow_interval_values(current);
    (values.into_iter().map(i18n::seek_step).collect(), selected)
}
/// The choices of the skip-intro row, in display order.
pub(super) static SKIP_MODES: LazyLock<[(lanterna_core::SkipMode, i18n::Key); 3]> =
    LazyLock::new(|| choices::SKIP_MODES.map(|mode| (mode, skip_mode_key(mode))));
/// The quality choices of casting to a TV, in the order the row shows them.
pub(super) static CAST_QUALITIES: LazyLock<[(Quality, i18n::Key); 4]> =
    LazyLock::new(|| choices::CAST_QUALITIES.map(|quality| (quality, cast_quality_key(quality))));
/// The window-size choices, in the order of the stepper.
pub(super) const WINDOW_SIZES: [WindowSize; 4] = choices::WINDOW_SIZES;

pub(super) fn window_size_label(size: WindowSize) -> &'static str {
    match size {
        WindowSize::Half => i18n::window_size_half(),
        WindowSize::Original => i18n::window_size_original(),
        WindowSize::Double => i18n::window_size_double(),
        WindowSize::Custom => i18n::window_size_custom(),
    }
}

pub(super) const MODES: [SubtitleMode; 3] = choices::SUBTITLE_MODES;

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
