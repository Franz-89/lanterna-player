//! Which interface language to use: how a language tag is matched to a bundled language and in which
//! order the saved choice, the installer's choice and the system languages are tried.
//!
//! The languages themselves are generated from each app's catalog, so every function takes the codes
//! the app bundles (`"it"`, `"pt-BR"`, `"zh-Hans"`...) and returns one of them.

/// Where the interface language came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LanguageSource {
    /// The language saved in the settings.
    Setting,
    /// The language chosen in the Windows installer.
    Installer,
    /// A language of the operating system.
    System,
    /// Nothing matched: the fallback language.
    Default,
}

fn find_code<'a>(bundled: &[&'a str], code: &str) -> Option<&'a str> {
    bundled
        .iter()
        .copied()
        .find(|bundled| bundled.eq_ignore_ascii_case(code))
}

/// Maps a language tag (`de`, `pt_BR`, `zh-Hans-CN`, `en-GB`) to a bundled code, or `None`.
/// Case-insensitive, `_` counts as `-`. An exact code wins; otherwise the primary language decides
/// (every `pt-*` is `pt-BR`). Traditional Chinese (`zh-TW`, `zh-HK`, `zh-MO`, `zh-Hant*`) is not
/// Simplified and never matches.
pub fn match_ui_language<'a>(tag: &str, bundled: &[&'a str]) -> Option<&'a str> {
    let tag = tag.trim().replace('_', "-").to_ascii_lowercase();
    if let Some(code) = find_code(bundled, &tag) {
        return Some(code);
    }
    let mut parts = tag.split('-');
    let primary = parts.next().unwrap_or_default();
    if primary == "zh" {
        let traditional = parts.any(|p| matches!(p, "tw" | "hk" | "mo" | "hant"));
        return if traditional {
            None
        } else {
            find_code(bundled, "zh-Hans")
        };
    }
    match primary {
        "pt" => find_code(bundled, "pt-BR"),
        _ => find_code(bundled, primary),
    }
}

/// Picks the interface language: the saved setting, then the installer's choice, then the first system
/// language that is bundled, then `fallback`. Values that match nothing are skipped.
pub fn choose_ui_language<'a>(
    setting: Option<&str>,
    installer: Option<&str>,
    system: &[String],
    bundled: &[&'a str],
    fallback: &'a str,
) -> (&'a str, LanguageSource) {
    let matching = |tag: &str| match_ui_language(tag, bundled);
    if let Some(code) = setting.and_then(matching) {
        return (code, LanguageSource::Setting);
    }
    if let Some(code) = installer.and_then(matching) {
        return (code, LanguageSource::Installer);
    }
    if let Some(code) = system.iter().find_map(|tag| matching(tag)) {
        return (code, LanguageSource::System);
    }
    (fallback, LanguageSource::Default)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUNDLED: &[&str] = &[
        "it", "en", "es", "fr", "de", "pt-BR", "ru", "zh-Hans", "ja", "ko",
    ];

    fn code(tag: &str) -> Option<&'static str> {
        match_ui_language(tag, BUNDLED)
    }

    fn list(tags: &[&str]) -> Vec<String> {
        tags.iter().map(|t| (*t).to_string()).collect()
    }

    fn resolve(setting: Option<&str>, installer: Option<&str>, system: &[String]) -> &'static str {
        choose_ui_language(setting, installer, system, BUNDLED, "en").0
    }

    #[test]
    fn language_tags_match_case_insensitively_and_exactly() {
        assert_eq!(code("pt-BR"), Some("pt-BR"));
        assert_eq!(code("PT_br"), Some("pt-BR"));
        assert_eq!(code("zh-Hans"), Some("zh-Hans"));
        assert_eq!(code("DE"), Some("de"));
        assert_eq!(code(" it "), Some("it"));
    }

    #[test]
    fn language_tags_match_by_primary_language() {
        for (tag, expected) in [
            ("de-AT", "de"),
            ("en-GB", "en"),
            ("es-MX", "es"),
            ("fr-CA", "fr"),
            ("pt-PT", "pt-BR"),
            ("pt", "pt-BR"),
            ("ru-RU", "ru"),
            ("ja-JP", "ja"),
            ("ko-KR", "ko"),
            ("it-CH", "it"),
        ] {
            assert_eq!(code(tag), Some(expected), "{tag}");
        }
    }

    #[test]
    fn chinese_matches_only_simplified() {
        for tag in ["zh-CN", "zh-SG", "zh-Hans", "zh-Hans-CN", "zh", "zh_cn"] {
            assert_eq!(code(tag), Some("zh-Hans"), "{tag}");
        }
        for tag in ["zh-TW", "zh-HK", "zh-MO", "zh-Hant", "zh-Hant-TW", "zh_tw"] {
            assert_eq!(code(tag), None, "{tag}");
        }
        assert_eq!(code("xx"), None);
        assert_eq!(code(""), None);
    }

    #[test]
    fn only_bundled_languages_match() {
        assert_eq!(match_ui_language("de-AT", &["it", "en"]), None);
        assert_eq!(match_ui_language("pt-PT", &["it", "en"]), None);
        assert_eq!(match_ui_language("zh-CN", &["it", "en"]), None);
        assert_eq!(match_ui_language("IT", &["it", "en"]), Some("it"));
    }

    #[test]
    fn language_precedence() {
        let os = list(&["fr-FR"]);
        assert_eq!(resolve(Some("de"), Some("ja"), &os), "de");
        assert_eq!(resolve(None, Some("ja"), &os), "ja");
        assert_eq!(resolve(None, None, &os), "fr");
        assert_eq!(resolve(Some("xx"), Some("ko-KR"), &os), "ko");
        assert_eq!(resolve(Some("xx"), Some("yy"), &os), "fr");
        let source = |s, i, sys: &[String]| choose_ui_language(s, i, sys, BUNDLED, "en").1;
        assert_eq!(source(Some("de"), None, &[]), LanguageSource::Setting);
        assert_eq!(source(None, Some("de"), &[]), LanguageSource::Installer);
        assert_eq!(source(None, None, &os), LanguageSource::System);
        assert_eq!(source(None, None, &[]), LanguageSource::Default);
    }

    #[test]
    fn system_languages_are_tried_in_order_and_unsupported_ones_skipped() {
        assert_eq!(
            resolve(None, None, &list(&["zh-TW", "sv-SE", "es-ES", "de-DE"])),
            "es"
        );
        assert_eq!(resolve(None, None, &list(&["zh-TW", "sv-SE"])), "en");
    }

    #[test]
    fn empty_inputs_give_the_fallback() {
        assert_eq!(resolve(None, None, &[]), "en");
        assert_eq!(resolve(Some(""), Some(""), &list(&[""])), "en");
        assert_eq!(
            choose_ui_language(None, None, &[], BUNDLED, "ja"),
            ("ja", LanguageSource::Default)
        );
    }
}
