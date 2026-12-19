use super::*;
use crate::strings::Lang;

#[test]
fn the_track_title_names_the_detected_language() {
    strings::set_language(Lang::En);
    assert_eq!(track_title(Some("it")), "Generated (Italian)");
    assert_eq!(track_title(Some("sv")), "Generated (Swedish)");
    assert_eq!(track_title(Some("xx")), "Generated (XX)");
    assert_eq!(track_title(None), "Generated");
    assert_eq!(track_title(Some("")), "Generated");
    strings::set_language(Lang::It);
    assert_eq!(track_title(Some("en")), "Generati (Inglese)");
}

#[test]
fn the_language_follows_the_entry_shown_not_the_one_before() {
    strings::set_language(Lang::En);
    let dir = std::env::temp_dir();
    let mut ui = SpeechUi::new(Dirs {
        models: dir.clone(),
        subtitles: dir.clone(),
        data: dir,
    });
    // The cache of the Italian audio track is shown when the file opens.
    assert_eq!(
        ui.shown_entry(Some("it".into()), Some(0)),
        "Generated (Italian)"
    );
    ui.confirm_entry();
    assert_eq!(ui.language.as_deref(), Some("it"));
    // The audio track is changed to English and generated: its new entry has no language yet.
    assert_eq!(ui.shown_entry(None, Some(1)), "Generated");
    assert_eq!(
        (ui.language.as_deref(), ui.stream),
        (Some("it"), Some(0)),
        "the entry shown stays until mpv has the new track"
    );
    ui.confirm_entry();
    assert_eq!(
        ui.language, None,
        "the Italian of the other entry would hide the translation into Italian"
    );
    assert_eq!(ui.stream, Some(1));
    assert_eq!(
        ui.shown_entry(Some("en".into()), Some(1)),
        "Generated (English)"
    );
    ui.confirm_entry();
    assert_eq!(ui.language.as_deref(), Some("en"));
}

#[test]
fn every_failure_has_its_own_message() {
    let all = [
        Fail::Network,
        Fail::Corrupt,
        Fail::Disk,
        Fail::Extract,
        Fail::Unavailable,
        Fail::Engine,
        Fail::MissingFfmpeg,
        Fail::Unknown,
    ];
    let keys: Vec<_> = all.iter().map(|f| failure_key(*f) as usize).collect();
    let mut unique = keys.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), keys.len());
}

#[test]
fn the_progress_message_names_the_part_being_downloaded() {
    strings::set_language(Lang::En);
    assert_eq!(
        download_text(Part::Engine, 42),
        "Downloading speech engine… 42%"
    );
    assert_eq!(
        download_text(Part::Model, 7),
        "Downloading speech model… 7%"
    );
}
