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

#[test]
fn whisper_knows_more_languages_than_have_an_english_name_here() {
    for (tag, code) in [
        ("ca", "ca"),
        ("cat", "ca"),
        ("Catalan", "ca"),
        ("english", "en"),
        ("ITA", "it"),
        ("pt-BR", "pt"),
        ("yue", "yue"),
        ("fil", "tl"),
        ("haitian creole", "ht"),
    ] {
        assert_eq!(whisper_code(tag), Some(code), "{tag}");
    }
    for tag in ["", "auto", "xx", "klingon"] {
        assert_eq!(whisper_code(tag), None, "{tag}");
    }
}
