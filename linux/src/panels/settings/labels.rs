//! The value tables and labels of the settings rows: choices, language lists and the detail text lines.

use super::*;

// ---------------------------------------------------------------------------- value tables

/// Languages offered for the audio and subtitle preferences (ISO 639-1 codes); their names come
/// from the interface language.
pub const LANGUAGES: [&str; 10] = ["it", "en", "fr", "de", "es", "pt", "ja", "ko", "zh", "ru"];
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
    let mut options: Vec<String> = LANGUAGES
        .iter()
        .map(|c| i18n::language_name(c).unwrap_or(c).to_string())
        .collect();
    options.push(i18n::no_language().to_string());
    let Some(code) = current
        .map(str::to_ascii_lowercase)
        .filter(|c| !c.is_empty())
    else {
        return (options, LANGUAGES.len());
    };
    if let Some(i) = LANGUAGES.iter().position(|c| *c == code) {
        return (options, i);
    }
    options.insert(
        0,
        i18n::language_name(&code).map_or_else(|| code.to_uppercase(), str::to_string),
    );
    (options, 0)
}

/// Preferred-language list after choosing option `index` of a row built by [`language_options`]
/// for `list`: the choice goes first, the other entries stay as fall-backs.
pub fn language_choice(list: &[String], index: usize) -> Vec<String> {
    let first = list.first().map(String::as_str);
    let unknown_first = first.is_some_and(|c| !LANGUAGES.contains(&c));
    let offset = usize::from(unknown_first);
    let mut out: Vec<String> = Vec::new();
    if index >= offset && index - offset < LANGUAGES.len() {
        out.push(LANGUAGES[index - offset].to_string());
    } else if index < offset {
        out.extend(first.map(str::to_string));
    }
    for l in list {
        if !out.contains(l) && out.len() < 3 && index != offset + LANGUAGES.len() {
            out.push(l.clone());
        }
    }
    out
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
