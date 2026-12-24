//! Which interface language to use: how a language tag is matched to a bundled language and in which
//! order the saved choice, the installer's choice and the system languages are tried.
//!
//! The languages themselves are generated from each app's catalog, so every function takes the codes
//! the app bundles (`"it"`, `"pt-BR"`, `"zh-Hans"`...) and returns one of them.

/// The interface languages in the order the settings list them, by code, written in their own language.
pub const UI_LANGUAGES: [(&str, &str); 10] = [
    ("it", "Italiano"),
    ("en", "English"),
    ("es", "Español"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("pt-BR", "Português (Brasil)"),
    ("ru", "Русский"),
    ("zh-Hans", "简体中文"),
    ("ja", "日本語"),
    ("ko", "한국어"),
];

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

/// The language tag of a POSIX locale value (`it_IT.UTF-8`, `sr_RS@latin`, `de`): the encoding and
/// the modifier are dropped and `_` becomes `-`. `C`, `POSIX` and empty values give nothing. The
/// one reader of locale values: the first-run language defaults and the interface language use it.
pub fn locale_tag(value: &str) -> Option<String> {
    let name = value.split(['.', '@']).next().unwrap_or_default().trim();
    if name.is_empty() || name == "C" || name == "POSIX" {
        return None;
    }
    Some(name.replace('_', "-"))
}

/// The names glibc's gettext treats as "no translation": exactly `C` or `POSIX`.
fn is_c_locale(value: &str) -> bool {
    matches!(value.trim(), "C" | "POSIX")
}

/// The user's languages in order of preference, from the environment values the C library and
/// gettext use. The effective locale is the first of `LC_ALL`, `LC_MESSAGES` and `LANG` that is
/// set. When it is `C` or `POSIX` (or nothing is set) `LANGUAGE` is ignored, as glibc does, and
/// there is no preference. Otherwise the `LANGUAGE` list (colon-separated) comes first, up to the
/// first `C` or `POSIX` entry, then the effective locale itself.
pub fn system_languages_from(
    language: Option<&str>,
    lc_all: Option<&str>,
    lc_messages: Option<&str>,
    lang: Option<&str>,
) -> Vec<String> {
    let locale = [lc_all, lc_messages, lang]
        .into_iter()
        .flatten()
        .find(|value| !value.trim().is_empty());
    let Some(locale) = locale.filter(|value| !is_c_locale(value)) else {
        return Vec::new();
    };
    let mut tags: Vec<String> = language
        .unwrap_or_default()
        .split(':')
        .take_while(|entry| !is_c_locale(entry))
        .filter_map(locale_tag)
        .collect();
    tags.extend(locale_tag(locale));
    tags
}

/// [`system_languages_from`] with the values of the process environment.
pub fn system_languages() -> Vec<String> {
    let var = |name: &str| std::env::var(name).ok();
    system_languages_from(
        var("LANGUAGE").as_deref(),
        var("LC_ALL").as_deref(),
        var("LC_MESSAGES").as_deref(),
        var("LANG").as_deref(),
    )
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

    #[test]
    fn environment_locales_become_language_tags() {
        let from = system_languages_from;
        assert_eq!(from(None, None, None, Some("fr_FR.UTF-8")), ["fr-FR"]);
        assert_eq!(from(None, None, None, Some("sr_RS@latin")), ["sr-RS"]);
        assert_eq!(from(None, None, None, Some("pt_BR.utf8@euro")), ["pt-BR"]);
        // LANGUAGE is a colon-separated list that comes first.
        assert_eq!(
            from(Some("de:fr_FR.UTF-8"), None, None, Some("it_IT.UTF-8")),
            ["de", "fr-FR", "it-IT"]
        );
        // LC_ALL beats LC_MESSAGES, which beats LANG; empty values are skipped.
        assert_eq!(
            from(None, Some("ja_JP"), Some("ko_KR"), Some("de")),
            ["ja-JP"]
        );
        assert_eq!(from(None, Some(""), Some("ko_KR"), Some("de")), ["ko-KR"]);
        assert_eq!(from(None, None, None, Some("de")), ["de"]);
        // The C locale and an empty environment say nothing.
        assert!(from(None, None, None, Some("C")).is_empty());
        assert!(from(Some(""), None, None, Some("POSIX")).is_empty());
        assert!(from(None, None, None, None).is_empty());
    }

    #[test]
    fn language_list_follows_glibc_rules() {
        let from = system_languages_from;
        // A C or POSIX effective locale ignores LANGUAGE, whichever variable sets it.
        assert!(from(Some("de"), None, None, Some("C")).is_empty());
        assert!(from(Some("de"), None, None, Some("POSIX")).is_empty());
        assert!(from(Some("de"), Some("C"), None, Some("it_IT.UTF-8")).is_empty());
        assert!(from(Some("de"), None, Some("C"), Some("it_IT.UTF-8")).is_empty());
        // Nothing set is the C locale too.
        assert!(from(Some("de"), None, None, None).is_empty());
        // A C.UTF-8 locale is a real one: LANGUAGE still applies.
        assert_eq!(from(Some("de"), None, None, Some("C.UTF-8")), ["de"]);
        // The first C or POSIX entry ends the list.
        assert_eq!(
            from(Some("de:C:fr"), None, None, Some("it_IT")),
            ["de", "it-IT"]
        );
        assert_eq!(from(Some("POSIX:fr"), None, None, Some("it_IT")), ["it-IT"]);
        // A later variable does not rescue an effective C locale.
        assert!(from(Some("fr"), Some("POSIX"), None, Some("de_DE")).is_empty());
    }
}
