use super::*;

#[test]
fn italian_catalogue_and_default_language() {
    assert_eq!(Lang::from_code("it"), Some(Lang::It));
    assert_eq!(Lang::It.code(), "it");
    assert_eq!(language(), Lang::It);
    for (index, value) in TEXT[Lang::It as usize].iter().enumerate() {
        assert!(!value.is_empty(), "Italian text at key index {index} is empty");
    }
}

#[test]
fn formatting_substitutes_placeholders() {
    for output in [
        window_title(Some("Film")),
        audio_window_title("Title", Some("Artist")),
        compass_help(90, 75),
        chapter(0, "Intro"),
        seek_offset(-10.0),
        speed(1.25),
        volume(79.6),
    ] {
        assert!(!output.contains('{'), "unsubstituted placeholder in {output:?}");
    }
    assert_eq!(chapter(0, "{number}"), "Capitolo 1: {number}");
    assert_eq!(chapter_tooltip("12:34", "Capitolo 1"), "12:34  \u{b7}  Capitolo 1");
    assert_eq!(menu_shortcut(menu_open_file(), "Ctrl+O"), "Apri file\u{2026}\tCtrl+O");
}

#[test]
fn titles_and_numbers() {
    assert_eq!(window_title(None), "Lanterna");
    assert_eq!(window_title(Some("Film")), "Film \u{2014} Lanterna");
    assert_eq!(field_of_view(75), "Campo visivo 75\u{b0}");
    assert_eq!(heading(90), "Direzione 90\u{b0}");
    assert_eq!(compass_help(90, 75), "Direzione 90\u{b0}, campo visivo 75\u{b0}");
    assert_eq!(volume(79.6), "Volume 80 %");
    assert_eq!(seek_offset(5.0), "+5 s");
    assert_eq!(seek_offset(-10.0), "\u{2212}10 s");
    assert_eq!(speed(1.25), "Velocit\u{e0} 1,25\u{d7}");
    assert_eq!(speed(1.0), "Velocit\u{e0} 1\u{d7}");
    assert_eq!(speed(0.5), "Velocit\u{e0} 0,5\u{d7}");
    assert_eq!(resume(754.0), "Ripresa da 12:34");
    assert_eq!(chapter(2, ""), "Capitolo 3");
    assert_eq!(chapter(0, "Intro"), "Capitolo 1: Intro");
    assert_eq!(updated_to("0.2.0"), "Aggiornato alla 0.2.0");
}

#[test]
fn about_spoken_label() {
    let libass = about_component_spoken("libass", "0.17.5", "ISC");
    assert_eq!(libass, "libass, 0.17.5, ISC");
    assert_eq!(about_component_spoken("zlib", "1.3", ""), "zlib, 1.3");
    assert_eq!(about_component_spoken("x", "", "MIT"), "x, MIT");
    assert_eq!(about_component_spoken("x", "", ""), "x");
    // A separator-like sequence inside the data is left untouched.
    assert_eq!(about_component_spoken("x", "1", "A \u{b7} B"), "x, 1, A \u{b7} B");
}

fn code(tag: &str) -> Option<&'static str> {
    match_language(tag).map(Lang::code)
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

fn list(tags: &[&str]) -> Vec<String> {
    tags.iter().map(|t| (*t).to_string()).collect()
}

#[test]
fn language_precedence() {
    let os = list(&["fr-FR"]);
    assert_eq!(resolve_language(Some("de"), Some("ja"), &os), Lang::De);
    assert_eq!(resolve_language(None, Some("ja"), &os), Lang::Ja);
    assert_eq!(resolve_language(None, None, &os), Lang::Fr);
    assert_eq!(resolve_language(Some("xx"), Some("ko-KR"), &os), Lang::Ko);
    assert_eq!(resolve_language(Some("xx"), Some("yy"), &os), Lang::Fr);
    assert_eq!(choose_language(Some("de"), None, &[]).1, LanguageSource::Setting);
    assert_eq!(choose_language(None, Some("de"), &[]).1, LanguageSource::Installer);
    assert_eq!(choose_language(None, None, &os).1, LanguageSource::System);
    assert_eq!(choose_language(None, None, &[]).1, LanguageSource::Default);
}

#[test]
fn system_languages_are_tried_in_order_and_unsupported_ones_skipped() {
    assert_eq!(resolve_language(None, None, &list(&["zh-TW", "sv-SE", "es-ES", "de-DE"])), Lang::Es);
    assert_eq!(resolve_language(None, None, &list(&["zh-TW", "sv-SE"])), Lang::En);
}

#[test]
fn empty_inputs_give_english() {
    assert_eq!(resolve_language(None, None, &[]), Lang::En);
    assert_eq!(resolve_language(Some(""), Some(""), &list(&[""])), Lang::En);
}

#[test]
fn language_list_and_codes() {
    let mut codes: Vec<&str> = Lang::ALL.iter().map(|lang| lang.code()).collect();
    codes.sort_unstable();
    let mut expected = ["it", "en", "es", "fr", "de", "pt-BR", "ru", "zh-Hans", "ja", "ko"];
    expected.sort_unstable();
    assert_eq!(codes, expected);
    for &lang in Lang::ALL {
        assert_eq!(Lang::from_code(lang.code()), Some(lang));
    }
    assert_eq!(Lang::from_code("xx"), None);
}

#[test]
fn every_language_formats_every_function_without_leftover_braces() {
    let original = language();
    for &lang in Lang::ALL {
        set_language(lang);
        let outputs = [
            window_title(Some("Film")),
            audio_window_title("Title", Some("Artist")),
            audio_details(Some("Artist"), Some("Album")),
            field_of_view(75),
            heading(90),
            compass_help(90, 75),
            volume(79.6),
            seek_offset(5.0),
            seek_offset(-10.0),
            speed(1.25),
            speed_label(1.25),
            menu_shortcut("Label", "Ctrl+O"),
            resume(754.0),
            chapter(0, ""),
            chapter(0, "Intro"),
            chapter_tooltip("12:34", "Chapter"),
            remaining_time(61.0),
            accessibility_time("Elapsed", "1:01"),
            seek_step(5),
            volume_step(5),
            about_version_label("0.2.0"),
            about_component_detail("1.0", "MIT"),
            about_component_spoken("name", "1.0", "MIT"),
            shortcut_spoken("Ctrl+O", "Open file"),
            subtitle_track("Track"),
            aspect_ratio("16:9"),
            audio_track("Track"),
            updated_to("0.2.0"),
            track_label(Some("Title"), Some("eng"), 1),
            track_label(None, None, 4),
        ];
        for output in outputs {
            assert!(!output.is_empty(), "{lang:?}: empty output");
            assert!(!output.contains('{') && !output.contains('}'), "{lang:?}: leftover brace in {output:?}");
        }
    }
    set_language(original);
}

#[test]
fn track_labels() {
    assert_eq!(track_label(None, Some("ita"), 1), "Italiano");
    assert_eq!(track_label(Some("Commento"), Some("eng"), 2), "Inglese (Commento)");
    assert_eq!(track_label(Some("Italiano"), Some("ita"), 2), "Italiano");
    assert_eq!(track_label(None, Some("xyz"), 3), "XYZ");
    assert_eq!(track_label(None, None, 4), "Traccia 4");
}
