use super::*;
use lanterna_core::panels::transcript::Label;
use lanterna_core::speech::run::Fail;
use lanterna_core::transcript::controller::{Status, Translation};
use windows::Win32::Foundation::HWND;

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

#[test]
fn the_language_button_says_what_it_is_when_it_has_the_room() {
    strings::set_language(Lang::En);
    let mut view = TranscriptView::new(660.0, 320.0).unwrap();
    let empty = View {
        status: Status::Empty,
        translation: Translation::None,
        lines: &[],
        current: None,
        translations: false,
        can_save: false,
        can_translate: false,
    };
    view.update(empty, words(), Instant::now());
    assert_eq!(
        view.drawn_text(Part::Language, 1000.0).as_deref(),
        Some("Spoken language: Automatic")
    );
    assert_eq!(
        view.drawn_text(Part::Language, 90.0).as_deref(),
        Some("Automatic")
    );
    assert_eq!(
        view.tooltip(Part::Language).as_deref(),
        Some("Spoken language: Automatic")
    );
}

#[test]
fn a_new_layer_says_that_its_panel_is_new() {
    let mut ui = Ui::new(HWND::default(), 1.0, (660, 480)).unwrap();
    assert!(ui.set_audio_panel(true));
    assert!(!ui.set_audio_panel(true));
    assert!(!ui.set_audio_panel(false));
    assert!(ui.set_audio_panel(true));
}
