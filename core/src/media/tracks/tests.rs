use super::*;

#[test]
fn older_tracks_deserialize_without_albumart() {
    let track: Track = serde_json::from_str(
        r#"{"id":1,"kind":"Video","default":false,"forced":false,"external":false}"#,
    )
    .unwrap();
    assert!(!track.albumart);
    assert!(!track.image);
}

fn t(id: i64, kind: TrackKind, lang: &str, default: bool, forced: bool) -> Track {
    Track {
        id,
        kind,
        title: None,
        lang: if lang.is_empty() {
            None
        } else {
            Some(lang.to_string())
        },
        codec: None,
        default,
        forced,
        external: false,
        albumart: false,
        image: false,
    }
}
fn a(id: i64, lang: &str, default: bool) -> Track {
    t(id, TrackKind::Audio, lang, default, false)
}
fn s(id: i64, lang: &str, forced: bool) -> Track {
    t(id, TrackKind::Subtitle, lang, false, forced)
}
fn prefs(audio: &[&str], sub: &[&str], mode: SubtitleMode) -> TrackPrefs {
    TrackPrefs {
        audio_languages: audio.iter().map(|x| x.to_string()).collect(),
        subtitle_languages: sub.iter().map(|x| x.to_string()).collect(),
        subtitle_mode: mode,
    }
}

#[test]
fn language_equivalences() {
    assert!(lang_matches("it", "ita"));
    assert!(lang_matches("ITA", "Italian"));
    assert!(lang_matches("fre", "fra"));
    assert!(lang_matches("fr", "fre"));
    assert!(lang_matches("de", "ger"));
    assert!(lang_matches("deu", "ger"));
    assert!(lang_matches("pt-BR", "por"));
    assert!(lang_matches("ja", "jpn"));
    assert!(lang_matches("es", "spa"));
    assert!(!lang_matches("it", "en"));
    assert!(!lang_matches("", ""));
    assert!(lang_matches("xx", "XX"));
}

#[test]
fn two_letter_preference_picks_three_letter_track() {
    let tracks = [a(1, "eng", true), a(2, "ita", false)];
    let c = choose_tracks(
        &tracks,
        &prefs(&["it", "en"], &["it", "en"], SubtitleMode::Auto),
    );
    assert_eq!(c.audio, Some(2));
}

#[test]
fn audio_prefers_language_order() {
    let tr = [a(1, "eng", true), a(2, "ita", false), a(3, "spa", false)];
    let c = choose_tracks(&tr, &prefs(&["it", "en"], &[], SubtitleMode::Off));
    assert_eq!(c.audio, Some(2));
    let c = choose_tracks(&tr, &prefs(&["fr", "es"], &[], SubtitleMode::Off));
    assert_eq!(c.audio, Some(3));
}

#[test]
fn audio_falls_back_to_default_then_first() {
    let tr = [a(1, "eng", false), a(2, "ger", true)];
    assert_eq!(
        choose_tracks(&tr, &prefs(&["it"], &[], SubtitleMode::Off)).audio,
        Some(2)
    );
    let tr = [a(5, "eng", false), a(6, "ger", false)];
    assert_eq!(
        choose_tracks(&tr, &prefs(&["it"], &[], SubtitleMode::Off)).audio,
        Some(5)
    );
    assert_eq!(
        choose_tracks(&[], &prefs(&["it"], &[], SubtitleMode::Off)).audio,
        None
    );
}

#[test]
fn subtitles_off() {
    let tr = [a(1, "eng", true), s(2, "ita", false)];
    let c = choose_tracks(&tr, &prefs(&["en"], &["it"], SubtitleMode::Off));
    assert_eq!(c.subtitle, None);
}

#[test]
fn subtitles_always_best_match() {
    let tr = [a(1, "eng", true), s(2, "fra", false), s(3, "ita", false)];
    let c = choose_tracks(&tr, &prefs(&["en"], &["it", "en"], SubtitleMode::Always));
    assert_eq!(c.subtitle, Some(3));
    let c = choose_tracks(&tr, &prefs(&["en"], &["de"], SubtitleMode::Always));
    assert_eq!(c.subtitle, Some(2)); // first, no default flag
    let c = choose_tracks(
        &[a(1, "eng", true)],
        &prefs(&["en"], &["it"], SubtitleMode::Always),
    );
    assert_eq!(c.subtitle, None);
}

#[test]
fn auto_forced_in_audio_language_wins() {
    let tr = [
        a(1, "ita", true),
        s(2, "ita", true),
        s(3, "ita", false),
        s(4, "eng", false),
    ];
    let c = choose_tracks(&tr, &prefs(&["it"], &["it"], SubtitleMode::Auto));
    assert_eq!(c.subtitle, Some(2));
}

#[test]
fn auto_none_when_audio_in_preferred_subtitle_language() {
    let tr = [a(1, "ita", true), s(2, "ita", false), s(3, "eng", false)];
    let c = choose_tracks(&tr, &prefs(&["it"], &["it"], SubtitleMode::Auto));
    assert_eq!(c.subtitle, None);
}

#[test]
fn auto_subtitle_when_audio_is_foreign() {
    let tr = [
        a(1, "eng", true),
        s(2, "ita", true),
        s(3, "ita", false),
        s(4, "eng", false),
    ];
    // forced track only in a different language than the audio: ignored; full Italian chosen.
    let c = choose_tracks(&tr, &prefs(&["en"], &["it"], SubtitleMode::Auto));
    assert_eq!(c.subtitle, Some(3));
    let tr = [a(1, "jpn", true), s(2, "eng", false)];
    let c = choose_tracks(&tr, &prefs(&["it"], &["it", "en"], SubtitleMode::Auto));
    assert_eq!(c.subtitle, None); // only the first preferred subtitle language counts
}

#[test]
fn auto_unknown_audio_language_still_offers_subtitle() {
    let tr = [a(1, "", true), s(2, "ita", false)];
    let c = choose_tracks(&tr, &prefs(&["it"], &["it"], SubtitleMode::Auto));
    assert_eq!(c.subtitle, Some(2));
}

#[test]
fn no_tracks_no_panic() {
    let c = choose_tracks(&[], &prefs(&[], &[], SubtitleMode::Auto));
    assert_eq!(
        c,
        TrackChoice {
            audio: None,
            subtitle: None
        }
    );
}

#[test]
fn remembered_tracks_override_languages_and_missing_ids_fall_back() {
    let tracks = [
        t(1, TrackKind::Audio, "eng", true, false),
        t(2, TrackKind::Audio, "ita", false, false),
        t(3, TrackKind::Subtitle, "eng", false, false),
        t(4, TrackKind::Subtitle, "ita", false, false),
    ];
    let prefs = prefs(&["en"], &["en"], SubtitleMode::Auto);
    let manual = FilePrefs {
        audio_track: Some(2),
        ..FilePrefs::default()
    };
    assert_eq!(
        choose_tracks_with_file_prefs(&tracks, &prefs, manual),
        TrackChoice {
            audio: Some(2),
            subtitle: Some(3)
        },
    );
    for (remembered, expected) in [
        (SubtitleTrackChoice::Track(4), Some(4)),
        (SubtitleTrackChoice::Track(99), Some(3)),
        (SubtitleTrackChoice::Off, None),
    ] {
        let file = FilePrefs {
            subtitle_track: Some(remembered),
            ..manual
        };
        assert_eq!(
            choose_tracks_with_file_prefs(&tracks, &prefs, file).subtitle,
            expected
        );
    }
    let unavailable = FilePrefs {
        audio_track: Some(99),
        ..FilePrefs::default()
    };
    assert_eq!(
        choose_tracks_with_file_prefs(&tracks, &prefs, unavailable),
        choose_tracks(&tracks, &prefs)
    );
}

#[test]
fn track_language_codes_cover_both_iso_forms_and_ignore_ascii_case() {
    assert_eq!(track_language_key("it"), Some(TrackLanguage::Italian));
    assert_eq!(track_language_key("ITA"), Some(TrackLanguage::Italian));
    assert_eq!(track_language_key("eng"), Some(TrackLanguage::English));
    for code in [
        "fre", "fra", "ger", "deu", "chi", "zho", "dut", "nld", "gre", "ell", "cze", "ces", "rum",
        "ron",
    ] {
        assert!(track_language_key(code).is_some(), "{code}");
    }
    assert_eq!(track_language_key("zho"), Some(TrackLanguage::Chinese));
    assert_eq!(track_language_key("uk"), Some(TrackLanguage::Ukrainian));
    // Only the exact codes: no region, no English names, nothing else.
    for code in ["pt-BR", "english", "xyz", "", "no", "he"] {
        assert_eq!(track_language_key(code), None, "{code}");
    }
}

#[test]
fn every_track_language_has_one_entry_in_the_table() {
    let mut seen = std::collections::HashSet::new();
    for (language, codes) in TRACK_LANGUAGE_CODES {
        assert!(seen.insert(*language));
        assert!(
            codes
                .iter()
                .all(|c| c.chars().all(|ch| ch.is_ascii_lowercase()))
        );
    }
    assert_eq!(seen.len(), 20);
}

#[test]
fn track_label_parts_pick_name_title_or_number() {
    use TrackLabelParts::*;
    let name = |s: &str| Name(s.to_string());
    assert_eq!(
        track_label_parts(None, Some("ita"), 1, Some("Italiano")),
        name("Italiano")
    );
    assert_eq!(
        track_label_parts(Some("Commento"), Some("eng"), 2, Some("Inglese")),
        NameWithTitle {
            name: "Inglese".into(),
            title: "Commento".into()
        },
    );
    // A title that repeats the name or the code (any ASCII case) is left out.
    assert_eq!(
        track_label_parts(Some("italiano"), Some("ita"), 2, Some("Italiano")),
        name("Italiano")
    );
    assert_eq!(
        track_label_parts(Some("ITA"), Some("ita"), 2, Some("Italiano")),
        name("Italiano")
    );
    // No known name: the code in capitals.
    assert_eq!(track_label_parts(None, Some("xyz"), 3, None), name("XYZ"));
    assert_eq!(
        track_label_parts(Some("xyz"), Some("xyz"), 3, None),
        name("XYZ")
    );
    assert_eq!(
        track_label_parts(Some("Dub"), Some("xyz"), 3, None),
        NameWithTitle {
            name: "XYZ".into(),
            title: "Dub".into()
        }
    );
    // Without a language: the title, else the number.
    assert_eq!(
        track_label_parts(Some("Main"), None, 4, None),
        Title("Main".into())
    );
    assert_eq!(track_label_parts(None, None, 4, None), Numbered(4));
    // Empty text is absent: an empty language or title never makes a label.
    assert_eq!(track_label_parts(None, Some(""), 5, None), Numbered(5));
    assert_eq!(track_label_parts(Some(""), Some(""), 5, None), Numbered(5));
    assert_eq!(track_label_parts(Some(""), None, 6, None), Numbered(6));
    assert_eq!(
        track_label_parts(Some(""), Some("ita"), 7, Some("Italiano")),
        name("Italiano")
    );
    assert_eq!(
        track_label_parts(Some("Main"), Some(""), 8, None),
        Title("Main".into())
    );
    // Non-ASCII titles compare byte-wise for case: "É" and "é" differ.
    assert_eq!(
        track_label_parts(Some("é"), Some("fr"), 1, Some("É")),
        NameWithTitle {
            name: "É".into(),
            title: "é".into()
        },
    );
}

#[test]
fn preferred_language_options_list_the_languages_and_find_the_current_one() {
    let base: Vec<String> = PREFERRED_LANGUAGES.iter().map(|c| c.to_string()).collect();
    let none = preferred_language_options(None);
    assert_eq!(
        (none.codes.clone(), none.selected),
        (base.clone(), 10),
        "no preference selects the extra option"
    );
    assert_eq!(preferred_language_options(Some("")).selected, 10);
    assert_eq!(preferred_language_options(Some("it")).selected, 0);
    assert_eq!(
        preferred_language_options(Some("RU")).selected,
        9,
        "case is ignored"
    );
    assert_eq!(preferred_language_options(Some("ru")).codes, base);
    // A language that is not offered is listed first, in lowercase.
    let sv = preferred_language_options(Some("SV"));
    assert_eq!(sv.selected, 0);
    assert_eq!(sv.codes[0], "sv");
    assert_eq!(&sv.codes[1..], &base[..]);
}

fn list(codes: &[&str]) -> Vec<String> {
    codes.iter().map(|c| c.to_string()).collect()
}

#[test]
fn the_chosen_preferred_language_goes_first_and_keeps_fallbacks() {
    assert_eq!(
        apply_preferred_language(&list(&["it", "en"]), 1),
        list(&["en", "it"])
    );
    assert_eq!(
        apply_preferred_language(&list(&["it", "en"]), 0),
        list(&["it", "en"])
    );
    assert_eq!(
        apply_preferred_language(&list(&["it", "en", "fr", "de"]), 3),
        list(&["de", "it", "en"]),
        "three at most"
    );
    assert_eq!(
        apply_preferred_language(&list(&["it", "en"]), PREFERRED_LANGUAGES.len()),
        Vec::<String>::new(),
        "no preference clears"
    );
    assert_eq!(apply_preferred_language(&[], 2), list(&["fr"]));
    assert_eq!(
        apply_preferred_language(&[], PREFERRED_LANGUAGES.len()),
        Vec::<String>::new()
    );
}

#[test]
fn an_unknown_first_language_shifts_the_choices_by_one() {
    let sv = list(&["sv", "en"]);
    assert_eq!(
        apply_preferred_language(&sv, 0),
        list(&["sv", "en"]),
        "the unknown language stays"
    );
    assert_eq!(apply_preferred_language(&sv, 1), list(&["it", "sv", "en"]));
    assert_eq!(apply_preferred_language(&sv, 2), list(&["en", "sv"]));
    assert_eq!(
        apply_preferred_language(&sv, 1 + PREFERRED_LANGUAGES.len()),
        Vec::<String>::new()
    );
    // Out of range: nothing is chosen, the old entries stay.
    assert_eq!(
        apply_preferred_language(&sv, 99),
        list(&["sv", "en"]).into_iter().collect::<Vec<_>>()
    );
    // The comparison with the offered codes is case-sensitive: "EN" counts as unknown.
    assert_eq!(
        apply_preferred_language(&list(&["EN"]), 1),
        list(&["it", "EN"])
    );
}

#[test]
fn cycling_walks_the_ids_in_order() {
    let ids = [10, 20, 30];
    assert_eq!(next_track_id(&ids, None, true), Some(10));
    assert_eq!(next_track_id(&ids, None, false), Some(10));
    assert_eq!(next_track_id(&ids, Some(10), true), Some(20));
    assert_eq!(next_track_id(&ids, Some(20), false), Some(30));
}

#[test]
fn the_last_track_wraps_or_ends_on_off() {
    let ids = [10, 20, 30];
    assert_eq!(next_track_id(&ids, Some(30), false), Some(10));
    assert_eq!(next_track_id(&ids, Some(30), true), None);
    assert_eq!(next_track_id(&[7], Some(7), false), Some(7));
    assert_eq!(next_track_id(&[7], Some(7), true), None);
}

#[test]
fn a_stale_current_track_starts_at_the_first() {
    assert_eq!(next_track_id(&[4, 5], Some(99), false), Some(4));
    assert_eq!(next_track_id(&[4, 5], Some(99), true), Some(4));
    assert_eq!(next_track_id(&[], Some(1), true), None);
    assert_eq!(next_track_id(&[], None, false), None);
}

#[test]
fn toggle_subtitles_remembers_last_used_and_falls_back_to_first() {
    assert_eq!(
        pick_toggle_subtitles(&[], None, None, None, None),
        (None, None)
    );
    assert_eq!(
        pick_toggle_subtitles(&[10, 20], None, None, None, None),
        (Some(10), None)
    );
    assert_eq!(
        pick_toggle_subtitles(&[10, 20], Some(20), None, Some(10), None),
        (None, None)
    );
    assert_eq!(
        pick_toggle_subtitles(&[10, 20], None, None, Some(20), None),
        (Some(20), None)
    );
    // Vanished track falls back to the first available track.
    assert_eq!(
        pick_toggle_subtitles(&[10, 20], None, None, Some(99), None),
        (Some(10), None)
    );
}

#[test]
fn toggle_subtitles_hides_and_restores_primary_and_secondary() {
    // Active secondary (with or without primary) turns both off.
    assert_eq!(
        pick_toggle_subtitles(&[10, 20, 30], Some(10), Some(20), None, None),
        (None, None)
    );
    assert_eq!(
        pick_toggle_subtitles(&[10, 20, 30], None, Some(20), Some(10), None),
        (None, None)
    );
    // Turning CC back on restores both when still valid and distinct.
    assert_eq!(
        pick_toggle_subtitles(&[10, 20, 30], None, None, Some(10), Some(20)),
        (Some(10), Some(20))
    );
    // Vanished secondary is omitted while primary restores.
    assert_eq!(
        pick_toggle_subtitles(&[10, 30], None, None, Some(10), Some(20)),
        (Some(10), None)
    );
    // Vanished primary keeps a valid secondary (even when it is first in the list) and picks
    // the primary fallback among the other tracks.
    assert_eq!(
        pick_toggle_subtitles(&[20, 30], None, None, Some(10), Some(20)),
        (Some(30), Some(20))
    );
    // Vanished primary falling back onto the only remaining track avoids selecting it twice.
    assert_eq!(
        pick_toggle_subtitles(&[20], None, None, Some(10), Some(20)),
        (Some(20), None)
    );
}
