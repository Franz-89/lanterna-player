use super::*;
use lanterna_core::panels::transcript::Label;
use lanterna_core::speech::run::Fail;

fn words() -> Words {
    Words {
        spoken: None,
        target: "Italian".into(),
        casting: false,
    }
}

fn label(id: &'static str, percent: Option<u8>) -> Label {
    Label { id, percent }
}

#[test]
fn the_words_on_the_buttons_are_filled() {
    strings::set_language(Lang::En);
    let (text, name) = button_texts(
        Part::Translate,
        label("transcript_translate", None),
        &words(),
    );
    assert_eq!(text, "Translate into Italian");
    assert_eq!(name, text);
    let (text, _) = button_texts(
        Part::StopTranslation,
        label("menu_translate_stop", Some(40)),
        &words(),
    );
    assert_eq!(text, "Stop translating (40%)");
    let (text, name) = button_texts(
        Part::Language,
        label("menu_speech_language", None),
        &words(),
    );
    assert_eq!(text, "Automatic");
    assert_eq!(name, "Spoken language: Automatic");
}

#[test]
fn the_messages_are_filled_and_an_unknown_failure_names_no_subtitles() {
    strings::set_language(Lang::En);
    assert_eq!(
        message_text(Message::Percent("transcript_working", 34)),
        "Transcribing 34%"
    );
    assert_eq!(
        message_text(Message::Failed(Fail::Disk)),
        "Could not transcribe the audio — Download failed: cannot write to the disk"
    );
    assert_eq!(
        message_text(Message::Failed(Fail::Unknown)),
        "Could not transcribe the audio"
    );
}
