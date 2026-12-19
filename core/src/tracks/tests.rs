use super::*;

#[test]
fn older_tracks_deserialize_without_albumart() {
    let track: Track = serde_json::from_str(
        r#"{"id":1,"kind":"Video","default":false,"forced":false,"external":false}"#,
    )
    .unwrap();
    assert!(!track.albumart);
}

fn t(id: i64, kind: TrackKind, lang: &str, default: bool, forced: bool) -> Track {
    Track {
        id,
        kind,
        title: None,
        lang: if lang.is_empty() { None } else { Some(lang.to_string()) },
        codec: None,
        default,
        forced,
        external: false,
        albumart: false,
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
    let c = choose_tracks(&tracks, &prefs(&["it", "en"], &["it", "en"], SubtitleMode::Auto));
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
    assert_eq!(choose_tracks(&tr, &prefs(&["it"], &[], SubtitleMode::Off)).audio, Some(2));
    let tr = [a(5, "eng", false), a(6, "ger", false)];
    assert_eq!(choose_tracks(&tr, &prefs(&["it"], &[], SubtitleMode::Off)).audio, Some(5));
    assert_eq!(choose_tracks(&[], &prefs(&["it"], &[], SubtitleMode::Off)).audio, None);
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
    let c = choose_tracks(&[a(1, "eng", true)], &prefs(&["en"], &["it"], SubtitleMode::Always));
    assert_eq!(c.subtitle, None);
}

#[test]
fn auto_forced_in_audio_language_wins() {
    let tr = [a(1, "ita", true), s(2, "ita", true), s(3, "ita", false), s(4, "eng", false)];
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
    let tr = [a(1, "eng", true), s(2, "ita", true), s(3, "ita", false), s(4, "eng", false)];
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
    assert_eq!(c, TrackChoice { audio: None, subtitle: None });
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
    let manual = FilePrefs { audio_track: Some(2), ..FilePrefs::default() };
    assert_eq!(
        choose_tracks_with_file_prefs(&tracks, &prefs, manual),
        TrackChoice { audio: Some(2), subtitle: Some(3) },
    );
    for (remembered, expected) in [
        (SubtitleTrackChoice::Track(4), Some(4)),
        (SubtitleTrackChoice::Track(99), Some(3)),
        (SubtitleTrackChoice::Off, None),
    ] {
        let file = FilePrefs { subtitle_track: Some(remembered), ..manual };
        assert_eq!(choose_tracks_with_file_prefs(&tracks, &prefs, file).subtitle, expected);
    }
    let unavailable = FilePrefs { audio_track: Some(99), ..FilePrefs::default() };
    assert_eq!(choose_tracks_with_file_prefs(&tracks, &prefs, unavailable), choose_tracks(&tracks, &prefs));
}
