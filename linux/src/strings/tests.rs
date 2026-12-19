use super::*;

#[test]
fn italian_is_the_default_and_every_text_is_filled() {
    assert_eq!(Lang::from_code("it"), Some(Lang::It));
    assert_eq!(language(), Lang::It);
    for &lang in Lang::ALL {
        for (index, value) in TEXT[lang as usize].iter().enumerate() {
            assert!(
                !value.is_empty(),
                "{lang:?} text at key index {index} is empty"
            );
        }
    }
}

#[test]
fn every_accessor_resolves_in_every_language() {
    let original = language();
    for &lang in Lang::ALL {
        set_language(lang);
        let fns: [fn() -> &'static str; 5] = [
            app_name,
            menu_button,
            pip_keep_on_top_hint,
            setting_ui_language,
            setting_ui_language_auto,
        ];
        for f in fns {
            assert!(!f().is_empty(), "{lang:?}");
        }
    }
    set_language(original);
}

#[test]
fn formatting_substitutes_placeholders() {
    assert_eq!(field_of_view(75), "Campo visivo 75\u{b0}");
    assert_eq!(heading(90), "Direzione 90\u{b0}");
    assert_eq!(
        compass_help(90, 75),
        "Direzione 90\u{b0}, campo visivo 75\u{b0}"
    );
    assert_eq!(seek_value("01:23", "10:00"), "01:23 di 10:00");
    assert_eq!(volume(79.6), "Volume 80 %");
    assert_eq!(seek_offset(5.0), "+5 s");
    assert_eq!(seek_offset(-10.0), "\u{2212}10 s");
    assert_eq!(speed(1.25), "Velocit\u{e0} 1,25\u{d7}");
    assert_eq!(speed(1.0), "Velocit\u{e0} 1\u{d7}");
    assert_eq!(speed(0.5), "Velocit\u{e0} 0,5\u{d7}");
    assert_eq!(chapter(2, ""), "Capitolo 3");
    assert_eq!(chapter(0, "Intro"), "Capitolo 1: Intro");
    assert_eq!(chapter(0, "{number}"), "Capitolo 1: {number}");
    assert_eq!(seek_step(5), "5 s");
    assert_eq!(volume_step(10), "10 %");
}

#[test]
fn format_text_fills_named_placeholders() {
    assert_eq!(
        format_text(Key::TrackLabelWithTitle, &[("name", "A"), ("title", "B")]),
        "A (B)"
    );
    set_language(Lang::En);
    assert_eq!(
        format_text(Key::SeekValue, &[("position", "1"), ("duration", "2")]),
        "1 of 2"
    );
    set_language(Lang::It);
}

#[test]
fn decimal_separator_follows_the_language() {
    set_language(Lang::En);
    assert!(speed(1.25).contains("1.25"), "{}", speed(1.25));
    set_language(Lang::De);
    assert!(speed(1.25).contains("1,25"), "{}", speed(1.25));
    set_language(Lang::It);
}

#[test]
fn track_labels() {
    assert_eq!(track_label(None, Some("ita"), 1), "Italiano");
    assert_eq!(
        track_label(Some("Commento"), Some("eng"), 2),
        "Inglese (Commento)"
    );
    assert_eq!(track_label(Some("Italiano"), Some("ita"), 2), "Italiano");
    assert_eq!(track_label(None, Some("xyz"), 3), "XYZ");
    assert_eq!(track_label(None, None, 4), "Traccia 4");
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
    assert_eq!(
        choose_language(Some("de"), &os),
        (Lang::De, LanguageSource::Setting)
    );
    assert_eq!(
        choose_language(None, &os),
        (Lang::Fr, LanguageSource::System)
    );
    assert_eq!(
        choose_language(Some("xx"), &os),
        (Lang::Fr, LanguageSource::System)
    );
    assert_eq!(
        choose_language(None, &[]),
        (Lang::En, LanguageSource::Default)
    );
    assert_eq!(choose_language(Some(""), &list(&[""])).0, Lang::En);
}

#[test]
fn system_languages_are_tried_in_order_and_unsupported_ones_skipped() {
    let tags = list(&["zh-TW", "sv-SE", "es-ES", "de-DE"]);
    assert_eq!(choose_language(None, &tags).0, Lang::Es);
    assert_eq!(
        choose_language(None, &list(&["zh-TW", "sv-SE"])).0,
        Lang::En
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
    let chosen = |tags: Vec<String>| choose_language(None, &tags).0;
    assert_eq!(
        chosen(from(None, None, None, Some("zh_CN.UTF-8"))),
        Lang::ZhHans
    );
    assert_eq!(
        chosen(from(None, None, None, Some("zh_TW.UTF-8"))),
        Lang::En
    );
    assert_eq!(
        chosen(from(Some("sv:ru"), None, None, Some("it"))),
        Lang::Ru
    );
    assert_eq!(chosen(from(None, None, None, Some("C"))), Lang::En);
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
    let chosen = |tags: Vec<String>| choose_language(None, &tags).0;
    assert_eq!(chosen(from(Some("fr"), None, None, Some("C"))), Lang::En);
}

#[test]
fn language_list_and_codes() {
    let mut codes: Vec<&str> = Lang::ALL.iter().map(|lang| lang.code()).collect();
    codes.sort_unstable();
    let mut expected = [
        "it", "en", "es", "fr", "de", "pt-BR", "ru", "zh-Hans", "ja", "ko",
    ];
    expected.sort_unstable();
    assert_eq!(codes, expected);
    for &lang in Lang::ALL {
        assert_eq!(Lang::from_code(lang.code()), Some(lang));
    }
    assert_eq!(Lang::from_code("xx"), None);
    for (lang, _) in UI_LANGUAGES {
        assert!(Lang::ALL.contains(&lang));
    }
}

#[test]
fn every_language_formats_every_function_without_leftover_braces() {
    let original = language();
    for &lang in Lang::ALL {
        set_language(lang);
        let outputs = [
            field_of_view(75),
            heading(90),
            compass_help(90, 75),
            seek_value("1:01", "2:02"),
            volume(79.6),
            seek_offset(5.0),
            seek_offset(-10.0),
            speed(1.25),
            chapter(0, ""),
            chapter(0, "Intro"),
            seek_step(5),
            volume_step(5),
            subtitle_track("Track"),
            aspect_ratio("16:9"),
            audio_track("Track"),
            audio_window_title("Title", Some("Artist")),
            audio_details(Some("Artist"), Some("Album")),
            track_label(Some("Title"), Some("eng"), 1),
            track_label(None, None, 4),
        ];
        for output in outputs {
            assert!(!output.is_empty(), "{lang:?}: empty output");
            assert!(
                !output.contains('{') && !output.contains('}'),
                "{lang:?}: leftover brace in {output:?}"
            );
        }
    }
    set_language(original);
}
