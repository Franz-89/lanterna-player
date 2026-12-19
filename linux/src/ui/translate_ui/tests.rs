use super::*;
use crate::strings::Lang;

#[test]
fn the_track_title_names_the_target_language() {
    strings::set_language(Lang::En);
    assert_eq!(track_title("it"), "Italian (translated)");
    assert_eq!(track_title("xx"), "XX (translated)");
}

#[test]
fn the_failure_messages_name_the_reason() {
    strings::set_language(Lang::En);
    let server = failure_message(TFail::Service(logic::TranslateFail::Server(401)));
    assert!(server.contains("401"), "{server}");
    assert_ne!(
        failure_message(TFail::Engine),
        failure_message(TFail::Source)
    );
    for lang in Lang::ALL {
        strings::set_language(*lang);
        for fail in [
            TFail::Engine,
            TFail::Source,
            TFail::MissingFfmpeg,
            TFail::Unknown,
            TFail::Download(speech::Fail::Network),
        ] {
            assert!(!failure_message(fail).is_empty(), "{lang:?} {fail:?}");
        }
    }
}

#[test]
fn each_kind_of_question_has_its_own_buttons() {
    assert_eq!(buttons_for(AskKind::Download), Buttons::Download);
    assert_eq!(buttons_for(AskKind::Ok), Buttons::OkCancel);
}
