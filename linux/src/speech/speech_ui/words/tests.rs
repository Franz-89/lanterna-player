use super::*;
use crate::i18n::Lang;

#[test]
fn the_track_title_names_the_language() {
    let generated = |code: Option<&str>| track_title(&TrackTitle::Generated(code.map(Into::into)));
    let translated = |code: &str| track_title(&TrackTitle::Translated(code.into()));
    i18n::set_language(Lang::En);
    assert_eq!(generated(Some("it")), "Generated (Italian)");
    assert_eq!(generated(Some("sv")), "Generated (Swedish)");
    assert_eq!(generated(Some("xx")), "Generated (XX)");
    assert_eq!(generated(None), "Generated");
    assert_eq!(generated(Some("")), "Generated");
    assert_eq!(translated("it"), "Italian (translated)");
    assert_eq!(translated("xx"), "XX (translated)");
    i18n::set_language(Lang::It);
    assert_eq!(generated(Some("en")), "Generati (Inglese)");
}

#[test]
fn every_failure_has_its_own_message_in_every_language() {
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
    for lang in Lang::ALL {
        i18n::set_language(*lang);
        let mut texts: Vec<String> = fails
            .iter()
            .map(|f| notice(Notice::GenerationFailed(*f)))
            .collect();
        texts.sort_unstable();
        texts.dedup();
        assert_eq!(texts.len(), fails.len(), "{lang:?}");
        for fail in [
            TFail::Engine,
            TFail::Source,
            TFail::MissingFfmpeg,
            TFail::Unknown,
            TFail::Download(Fail::Disk),
        ] {
            let text = notice(Notice::TranslationFailed(fail));
            assert!(!text.is_empty(), "{lang:?} {fail:?}");
        }
    }
}

#[test]
fn a_failed_translation_names_the_reason() {
    i18n::set_language(Lang::En);
    let failed = |fail| notice(Notice::TranslationFailed(fail));
    let server = failed(TFail::Service(TranslateFail::Server(401)));
    assert!(server.contains("401"), "{server}");
    assert_ne!(failed(TFail::Engine), failed(TFail::Source));
    // A full disk is not a network that is away.
    let disk = notice(Notice::GenerationFailed(Fail::Disk));
    assert_eq!(failed(TFail::Download(Fail::Disk)), disk);
}

#[test]
fn the_progress_message_names_the_part_being_downloaded() {
    i18n::set_language(Lang::En);
    assert_eq!(
        notice(Notice::Downloading(Part::Engine, 42)),
        "Downloading speech engine… 42%"
    );
    assert_eq!(
        notice(Notice::Downloading(Part::Model, 7)),
        "Downloading speech model… 7%"
    );
}

#[test]
fn each_kind_of_question_has_its_own_buttons() {
    assert_eq!(buttons_for(AskKind::Download), Buttons::Download);
    assert_eq!(buttons_for(AskKind::Ok), Buttons::OkCancel);
}
