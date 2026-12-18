//! Language helpers: whisper codes (ISO 639-1) against the interface languages and English names.

use crate::tracks::{canonical_language, lang_matches};

/// The interface languages; also the targets offered for translation.
pub const UI_LANGUAGES: [&str; 10] = ["it", "en", "es", "fr", "de", "pt-BR", "ru", "zh-Hans", "ja", "ko"];

/// English names of whisper's languages, by ISO 639-1 code.
const NAMES: &[(&str, &str)] = &[
    ("it", "Italian"), ("en", "English"), ("es", "Spanish"), ("fr", "French"), ("de", "German"), ("pt", "Portuguese"),
    ("ru", "Russian"), ("zh", "Chinese"), ("ja", "Japanese"), ("ko", "Korean"), ("nl", "Dutch"), ("sv", "Swedish"),
    ("no", "Norwegian"), ("da", "Danish"), ("fi", "Finnish"), ("pl", "Polish"), ("cs", "Czech"), ("tr", "Turkish"),
    ("ar", "Arabic"), ("hi", "Hindi"), ("el", "Greek"), ("he", "Hebrew"), ("hu", "Hungarian"), ("ro", "Romanian"),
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
    UI_LANGUAGES.iter().copied().find(|ui| canonical_language(ui) == code)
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
mod tests {
    use super::*;

    #[test]
    fn names_for_prompts() {
        assert_eq!(english_name("it"), Some("Italian"));
        assert_eq!(english_name("ita"), Some("Italian"));
        assert_eq!(english_name("pt-BR"), Some("Brazilian Portuguese"));
        assert_eq!(english_name("pt"), Some("Portuguese"));
        assert_eq!(english_name("zh-Hans"), Some("Simplified Chinese"));
        assert_eq!(english_name("zh_TW"), Some("Traditional Chinese"));
        assert_eq!(english_name("ko"), Some("Korean"));
        assert_eq!(english_name("xx"), None);
    }

    #[test]
    fn every_ui_language_has_a_name() {
        for ui in UI_LANGUAGES {
            assert!(english_name(ui).is_some(), "{ui}");
            assert_eq!(ui_language_for(ui), Some(ui));
        }
    }

    #[test]
    fn whisper_codes_map_to_ui_languages() {
        assert_eq!(ui_language_for("pt"), Some("pt-BR"));
        assert_eq!(ui_language_for("zh"), Some("zh-Hans"));
        assert_eq!(ui_language_for("fr"), Some("fr"));
        assert_eq!(ui_language_for("nl"), None);
    }

    #[test]
    fn same_language_ignores_region_and_code_style() {
        assert!(is_same_language("it", "it"));
        assert!(is_same_language("pt", "pt-BR"));
        assert!(is_same_language("english", "en"));
        assert!(!is_same_language("en", "it"));
        assert!(!is_same_language("", ""));
    }

    #[test]
    fn cache_tags() {
        assert_eq!(cache_tag(None), "auto");
        assert_eq!(cache_tag(Some("  ")), "auto");
        assert_eq!(cache_tag(Some("pt_BR")), "pt-br");
    }
}
