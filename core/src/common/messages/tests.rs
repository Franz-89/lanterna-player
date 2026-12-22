use std::collections::HashMap;

use super::*;

pub(crate) const CODES: [&str; 10] = [
    "de", "en", "es", "fr", "it", "ja", "ko", "pt-BR", "ru", "zh-Hans",
];

/// The shared catalog of one language, read from the translation file the apps are built from.
pub(crate) fn catalog(code: &str) -> HashMap<String, String> {
    let source = match code {
        "de" => include_str!("../../../../shared/i18n/de.toml"),
        "en" => include_str!("../../../../shared/i18n/en.toml"),
        "es" => include_str!("../../../../shared/i18n/es.toml"),
        "fr" => include_str!("../../../../shared/i18n/fr.toml"),
        "it" => include_str!("../../../../shared/i18n/it.toml"),
        "ja" => include_str!("../../../../shared/i18n/ja.toml"),
        "ko" => include_str!("../../../../shared/i18n/ko.toml"),
        "pt-BR" => include_str!("../../../../shared/i18n/pt-BR.toml"),
        "ru" => include_str!("../../../../shared/i18n/ru.toml"),
        "zh-Hans" => include_str!("../../../../shared/i18n/zh-Hans.toml"),
        other => panic!("no catalog for {other}"),
    };
    let table: toml::Table = source.parse().unwrap();
    table
        .into_iter()
        .map(|(key, value)| (key, value.as_str().unwrap().to_string()))
        .collect()
}

#[test]
fn every_word_is_in_every_language() {
    for code in CODES {
        let catalog = catalog(code);
        for word in Word::ALL {
            assert!(
                catalog.contains_key(word.id()),
                "{code} lacks {}",
                word.id()
            );
        }
    }
}

#[test]
fn word_positions_follow_the_catalog() {
    let all: Vec<&str> = Word::ALL.iter().map(|word| word.id()).collect();
    let positions = word_positions(&all);
    assert_eq!(positions.len(), Word::ALL.len());
    assert_eq!(positions[Word::Speed as usize], Word::Speed as usize);
}

/// Every text, in the ten languages, for values at and around the boundaries (a day and more, huge
/// sizes, zero and NaN) equals the output of the Windows and Linux code before the rules moved here;
/// `expected.tsv` was written by running that old code. The Mac wrote the clock of "Resumed from" as
/// `1:05` where the others wrote `01:05`: the padded form won. `format_gib` and `format_secs` rows come
/// from the old settings-panel helpers, which already used the language's separator; the sentences of the
/// translation dialogs that carry those sizes are new behaviour (they wrote "." before) and are tested
/// in `speech::texts`, not here.
#[test]
fn texts_equal_the_ones_the_apps_wrote_before() {
    let expected = include_str!("expected.tsv");
    let mut lines = expected.lines();
    for code in CODES {
        let catalog = catalog(code);
        let text = |word: Word| catalog[word.id()].as_str();
        for (name, value) in cases(&text) {
            let want = lines.next().expect("expected.tsv is shorter");
            let got = format!("{code}\t{name}\t{}", value.replace('\n', "\\n"));
            assert_eq!(got, want);
        }
    }
    assert_eq!(lines.next(), None, "expected.tsv is longer");
}

fn cases(text: Lookup) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut add = |name: String, value: String| out.push((name, value));
    for f in [
        0.25,
        0.5,
        0.75,
        1.0,
        1.005,
        1.25,
        1.0 / 3.0,
        1.5,
        2.0,
        4.0,
        0.0,
        f64::NAN,
        1e12,
    ] {
        add(format!("speed({f})"), speed(text, f));
        add(format!("speed_label({f})"), speed_label(text, f));
    }
    for p in [0.0, 49.5, 99.6, 100.0, 130.0, -0.4, f64::NAN, 1e30] {
        add(format!("volume({p})"), volume(text, p));
    }
    add("volume_step(2)".into(), volume_step(text, 2));
    add("seek_step(10)".into(), seek_step(text, 10));
    for s in [5.0, 0.4, -0.4, -0.5, -10.0, 59.5] {
        add(format!("seek_offset({s})"), seek_offset(text, s));
    }
    add("seek_percent(50)".into(), seek_percent(text, 50, "05:00"));
    add("chapter(0,'')".into(), chapter(text, 0, ""));
    add("chapter(2,Intro)".into(), chapter(text, 2, "Intro"));
    add(
        "acc_time".into(),
        accessibility_time(text, "Label", "01:23"),
    );
    add("field_of_view(90)".into(), field_of_view(text, 90));
    add("heading(0)".into(), heading(text, 0));
    add("heading(359)".into(), heading(text, 359));
    add("compass_help(10,90)".into(), compass_help(text, 10, 90));
    add(
        "shortcut_spoken".into(),
        shortcut_spoken(text, "Ctrl+O", "Open"),
    );
    add("subtitle_track".into(), subtitle_track(text, "English"));
    add("audio_track".into(), audio_track(text, "Italiano"));
    add("aspect_ratio".into(), aspect_ratio(text, "16:9"));
    for l in [
        "it", "ita", "ENG", "fre", "zho", "ron", "ukr", "xx", "pt-BR", "",
    ] {
        add(
            format!("language_name({l})"),
            language_name(text, l).unwrap_or("-").to_string(),
        );
    }
    let labels: [(Option<&str>, Option<&str>, i64); 10] = [
        (None, None, 3),
        (Some(""), Some(""), 4),
        (Some("Commentary"), None, 1),
        (None, Some("it"), 1),
        (Some("Italiano"), Some("it"), 1),
        (Some("ITALIANO"), Some("ita"), 1),
        (Some("Forced"), Some("ita"), 1),
        (None, Some("xx"), 1),
        (Some("xx"), Some("XX"), 1),
        (Some("Director"), Some("xx"), 1),
    ];
    for (title, lang, id) in labels {
        add(
            format!("track_label({title:?},{lang:?},{id})"),
            track_label(text, title, lang, id),
        );
    }
    for ms in [-1000, -50, 0, 50, 100] {
        add(format!("delay_ms({ms})"), delay_ms(text, ms));
    }
    for s in [
        0.0,
        5.9,
        65.0,
        3599.9,
        3600.0,
        3725.0,
        -3.0,
        f64::NAN,
        86399.9,
        86400.0,
        90000.0,
        360000.0,
        f64::INFINITY,
        1e300,
    ] {
        add(format!("resume({s})"), resume(text, s));
        add(format!("remaining_time({s})"), remaining_time(text, s));
    }
    let details: [(Option<&str>, Option<&str>); 5] = [
        (None, None),
        (Some("Artist"), None),
        (None, Some("Album")),
        (Some("  A "), Some(" B ")),
        (Some(" "), Some("B")),
    ];
    for (artist, album) in details {
        add(
            format!("audio_details({artist:?},{album:?})"),
            audio_details(text, artist, album),
        );
    }
    let titles: [(&str, Option<&str>); 4] = [
        ("Song", None),
        ("Song", Some("Band")),
        ("Song", Some("  ")),
        ("Song", Some(" Band ")),
    ];
    for (title, artist) in titles {
        add(
            format!("audio_window_title({title},{artist:?})"),
            audio_window_title(text, title, artist).unwrap_or_else(|| title.to_string()),
        );
    }
    for g in [
        0.0f32,
        1.0,
        5.04,
        5.05,
        5.5,
        5.96,
        7.25,
        11.99,
        24.0,
        1e6,
        1e10,
        f32::NAN,
    ] {
        add(format!("format_gib({g})"), format_gib(text, g));
    }
    for s in [0.0, 2.04, 2.05, 2.96, 10.0, 12.34, 86400.0, 1e12, f64::NAN] {
        add(format!("format_secs({s})"), format_secs(text, s));
    }
    out
}
