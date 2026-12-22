//! The value tables behind the settings rows (languages, steps, modes, qualities).

use std::sync::LazyLock;

use crate::strings::{self, Key};
use lanterna_core::cast::Quality;
use lanterna_core::media::tracks::{apply_preferred_language, preferred_language_options};
use lanterna_core::settings::WindowSize;
use lanterna_core::settings::choices;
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

pub use lanterna_core::settings::choices::{
    SEEK_STEPS, VOLUME_STEPS, slideshow_choices as slideshow_interval_values,
};

pub fn slideshow_interval_options(current: u32) -> (Vec<String>, usize) {
    let (values, selected) = slideshow_interval_values(current);
    let options = values.into_iter().map(strings::seek_step).collect();
    (options, selected)
}

pub(crate) const MODES: [SubtitleMode; 3] = choices::SUBTITLE_MODES;

type WindowSizeLabel = fn() -> &'static str;

/// The text key of a skip-intro choice. A new variant does not compile until it has one.
fn skip_mode_key(mode: SkipMode) -> Key {
    match mode {
        SkipMode::Ask => Key::SkipModeAsk,
        SkipMode::Auto => Key::SkipModeAuto,
        SkipMode::Never => Key::SkipModeNever,
    }
}

fn window_size_label(size: WindowSize) -> WindowSizeLabel {
    match size {
        WindowSize::Half => strings::window_size_half,
        WindowSize::Original => strings::window_size_original,
        WindowSize::Double => strings::window_size_double,
        WindowSize::Custom => strings::window_size_custom,
    }
}

fn speech_model_key(model: ModelChoice) -> Key {
    match model {
        ModelChoice::Auto => Key::SpeechModelAuto,
        ModelChoice::Accurate => Key::SpeechModelAccurate,
        ModelChoice::Fast => Key::SpeechModelFast,
    }
}

fn translation_model_key(model: TranslationChoice) -> Key {
    match model {
        TranslationChoice::Auto => Key::TranslationModelAuto,
        TranslationChoice::Light => Key::TranslationModelLight,
        TranslationChoice::Accurate => Key::TranslationModelAccurate,
    }
}

fn cast_quality_key(quality: Quality) -> Key {
    match quality {
        Quality::Auto => Key::CastQualityAuto,
        Quality::P1080 => Key::CastQuality1080,
        Quality::P720 => Key::CastQuality720,
        Quality::P2160 => Key::CastQuality2160,
    }
}

/// The choices of the skip-intro row, in the display order of the core list.
pub(crate) static SKIP_MODES: LazyLock<[(SkipMode, Key); 3]> =
    LazyLock::new(|| choices::SKIP_MODES.map(|mode| (mode, skip_mode_key(mode))));

pub(crate) static WINDOW_SIZES: LazyLock<[(WindowSize, WindowSizeLabel); 4]> =
    LazyLock::new(|| choices::WINDOW_SIZES.map(|size| (size, window_size_label(size))));

/// The choices of the model for generated subtitles, in display order.
pub static SPEECH_MODELS: LazyLock<[(ModelChoice, Key); 3]> =
    LazyLock::new(|| choices::SPEECH_MODELS.map(|model| (model, speech_model_key(model))));

/// The choices of the local translation model, in display order.
pub static TRANSLATION_MODELS: LazyLock<[(TranslationChoice, Key); 3]> = LazyLock::new(|| {
    choices::TRANSLATION_MODELS.map(|model| (model, translation_model_key(model)))
});

pub(crate) static CAST_QUALITIES: LazyLock<[(Quality, Key); 4]> =
    LazyLock::new(|| choices::CAST_QUALITIES.map(|quality| (quality, cast_quality_key(quality))));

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
