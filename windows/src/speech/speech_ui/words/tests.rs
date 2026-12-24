use super::*;
use crate::speech::Part;
use crate::strings::Lang;

#[test]
fn the_track_title_names_the_language() {
    let generated = |code: Option<&str>| track_title(&TrackTitle::Generated(code.map(Into::into)));
    let translated = |code: &str| track_title(&TrackTitle::Translated(code.into()));
    strings::set_language(Lang::En);
    assert_eq!(generated(Some("it")), "Generated (Italian)");
    assert_eq!(generated(Some("sv")), "Generated (Swedish)");
    assert_eq!(generated(Some("xx")), "Generated (XX)");
    assert_eq!(generated(None), "Generated");
    assert_eq!(generated(Some("")), "Generated");
    assert_eq!(translated("it"), "Italian (translated)");
    assert_eq!(translated("xx"), "XX (translated)");
}

#[test]
fn every_failure_has_its_own_message() {
    strings::set_language(Lang::En);
    let fails = [
        Fail::Network,
        Fail::Corrupt,
        Fail::Disk,
        Fail::Extract,
        Fail::Unavailable,
        Fail::Engine,
        Fail::MissingFfmpeg,
        Fail::Unknown,
    ];
    let mut texts: Vec<String> = fails
        .iter()
        .map(|f| notice(Notice::GenerationFailed(*f)).text())
        .collect();
    texts.sort_unstable();
    texts.dedup();
    assert_eq!(texts.len(), fails.len());
}

#[test]
fn a_failed_translation_names_the_reason() {
    strings::set_language(Lang::En);
    let failed = |fail| notice(Notice::TranslationFailed(fail)).text();
    let server = failed(TFail::Service(TranslateFail::Server(502)));
    assert!(server.contains("502"), "{server}");
    assert_ne!(failed(TFail::Engine), failed(TFail::Source));
    // A full disk is not a network that is away.
    let disk = notice(Notice::GenerationFailed(Fail::Disk)).text();
    assert_eq!(failed(TFail::Download(Fail::Disk)), disk);
}

#[test]
fn the_progress_message_names_the_part_being_downloaded() {
    strings::set_language(Lang::En);
    assert_eq!(
        notice(Notice::Downloading(Part::Engine, 42)).text(),
        "Downloading speech engine… 42%"
    );
    assert_eq!(
        notice(Notice::Downloading(Part::Model, 7)).text(),
        "Downloading speech model… 7%"
    );
}
