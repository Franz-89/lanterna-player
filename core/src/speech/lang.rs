//! Language helpers: whisper codes (ISO 639-1) against the interface languages and English names.

use crate::media::tracks::{canonical_language, lang_matches};

/// The interface languages; also the targets offered for translation.
pub const UI_LANGUAGES: [&str; 10] = [
    "it", "en", "es", "fr", "de", "pt-BR", "ru", "zh-Hans", "ja", "ko",
];

/// The languages a transcript can be translated into, in the order of the spoken-language menu:
/// those of [`crate::media::tracks::PREFERRED_LANGUAGES`] that the translation model supports. Its
/// model cards (huggingface.co/tencent/Hy-MT3-1.8B and -7B, read on 2026-12-24) list all of them.
/// Portuguese and Chinese are the variants of the interface.
pub const TRANSCRIPT_TARGETS: [&str; 10] = [
    "it", "en", "fr", "de", "es", "pt-BR", "ja", "ko", "zh-Hans", "ru",
];

/// The entry of [`TRANSCRIPT_TARGETS`] that `tag` names: itself, or a tag without a region or a
/// script (`pt`, `por`, `zh`). `zh-Hant` and `pt-PT` are not among them.
pub fn transcript_target(tag: &str) -> Option<&'static str> {
    let tag = tag.trim();
    let bare = !tag.contains(['-', '_']);
    TRANSCRIPT_TARGETS.into_iter().find(|target| {
        target.eq_ignore_ascii_case(tag)
            || (bare && canonical_language(target) == canonical_language(tag))
    })
}

/// English names of whisper's languages, by ISO 639-1 code.
const NAMES: &[(&str, &str)] = &[
    ("it", "Italian"),
    ("en", "English"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("de", "German"),
    ("pt", "Portuguese"),
    ("ru", "Russian"),
    ("zh", "Chinese"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("nl", "Dutch"),
    ("sv", "Swedish"),
    ("no", "Norwegian"),
    ("da", "Danish"),
    ("fi", "Finnish"),
    ("pl", "Polish"),
    ("cs", "Czech"),
    ("tr", "Turkish"),
    ("ar", "Arabic"),
    ("hi", "Hindi"),
    ("el", "Greek"),
    ("he", "Hebrew"),
    ("hu", "Hungarian"),
    ("ro", "Romanian"),
    ("uk", "Ukrainian"),
];

/// English name for a prompt (`it` → `Italian`, `pt-BR` → `Brazilian Portuguese`, `zh-Hans` →
/// `Simplified Chinese`); `None` for a language not in the table.
pub fn english_name(tag: &str) -> Option<&'static str> {
    match tag.trim().to_lowercase().replace('_', "-").as_str() {
        "pt-br" => return Some("Brazilian Portuguese"),
        "zh-hans" | "zh-cn" => return Some("Simplified Chinese"),
        "zh-hant" | "zh-tw" => return Some("Traditional Chinese"),
        _ => {}
    }
    let code = canonical_language(tag);
    NAMES.iter().find(|(c, _)| *c == code).map(|(_, n)| *n)
}

/// The interface language that matches a whisper code (`pt` → `pt-BR`, `zh` → `zh-Hans`).
pub fn ui_language_for(code: &str) -> Option<&'static str> {
    let code = canonical_language(code);
    UI_LANGUAGES
        .iter()
        .copied()
        .find(|ui| canonical_language(ui) == code)
}

/// True when the speech is already in the target language, so no translation is needed.
pub fn is_same_language(spoken: &str, target: &str) -> bool {
    lang_matches(spoken, target)
}

/// The tag used in cache keys for a target language: `auto` for the original speech.
pub fn cache_tag(target: Option<&str>) -> String {
    match target.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => t.to_lowercase().replace('_', "-"),
        None => "auto".into(),
    }
}

#[cfg(test)]
mod tests;
