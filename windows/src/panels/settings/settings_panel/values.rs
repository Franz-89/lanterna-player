//! The value tables behind the settings rows (languages, steps, modes, qualities).

use lanterna_core::SubtitleMode;
use lanterna_core::cast::Quality;
use lanterna_core::settings::WindowSize;
use lanterna_core::speech::{ModelChoice, TranslationChoice};
pub use lanterna_kit::strings::UI_LANGUAGES;
use crate::strings::{self, Key};

pub(crate) fn ui_language_index(setting: Option<&str>) -> usize {
    setting
        .and_then(strings::match_language)
        .and_then(|lang| UI_LANGUAGES.iter().position(|(choice, _)| *choice == lang))
        .map_or(0, |index| index + 1)
}

/// Languages offered for the audio and subtitle preferences, with their ISO 639-1 codes.
pub const LANGUAGES: [(&str, Key); 10] = [
    ("it", Key::LangIt),
    ("en", Key::LangEn),
    ("fr", Key::LangFr),
    ("de", Key::LangDe),
    ("es", Key::LangEs),
    ("pt", Key::LangPt),
    ("ja", Key::LangJa),
    ("ko", Key::LangKo),
    ("zh", Key::LangZh),
    ("ru", Key::LangRu),
];

pub const SEEK_STEPS: [u32; 2] = [5, 10];

pub const VOLUME_STEPS: [u32; 3] = [2, 5, 10];

pub(crate) const MODES: [SubtitleMode; 3] = [SubtitleMode::Auto, SubtitleMode::Always, SubtitleMode::Off];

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
    let mut options: Vec<String> = LANGUAGES.iter().map(|(_, key)| strings::text(*key).to_string()).collect();
    options.push(strings::no_language().to_string());
    let Some(code) = current.map(str::to_ascii_lowercase).filter(|c| !c.is_empty()) else {
        return (options, LANGUAGES.len());
    };
    if let Some(i) = LANGUAGES.iter().position(|(c, _)| *c == code) {
        return (options, i);
    }
    options.insert(0, strings::language_name(&code).map_or_else(|| code.to_uppercase(), str::to_string));
    (options, 0)
}

/// Preferred-language list after choosing option `index` of a row built by [`language_options`]
/// for `list`: the choice goes first, the other entries stay as fall-backs.
pub fn language_choice(list: &[String], index: usize) -> Vec<String> {
    let first = list.first().map(String::as_str);
    let unknown_first = first.is_some_and(|c| !LANGUAGES.iter().any(|(l, _)| *l == c));
    let offset = usize::from(unknown_first);
    let mut out: Vec<String> = Vec::new();
    if index >= offset && index - offset < LANGUAGES.len() {
        out.push(LANGUAGES[index - offset].0.to_string());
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
