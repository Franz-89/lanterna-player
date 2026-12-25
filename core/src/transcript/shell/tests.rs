use super::*;
use crate::panels::transcript::Notice;
use crate::speech::run::Fail;

#[test]
fn a_percent_that_moves_is_said_once_and_a_notice_is_no_state() {
    let working = |p| Some(Message::Percent("transcript_working", p));
    let (say, said) = worth_saying(None, working(1));
    assert_eq!(say, working(1));
    let (say, said) = worth_saying(said, working(2));
    assert_eq!(say, None);

    let copied = Some(Message::Text(Notice::Copied.id()));
    let (say, said) = worth_saying(said, copied);
    assert_eq!(say, None, "said when it shows");
    // The state that returns after the notice is not said again.
    let (say, said) = worth_saying(said, working(9));
    assert_eq!(say, None);

    let failed = Some(Message::Failed(Fail::Disk));
    let (say, said) = worth_saying(said, failed);
    assert_eq!(say, failed);
    // Gone, and there again.
    let (_, said) = worth_saying(said, working(0));
    let (say, _) = worth_saying(said, failed);
    assert_eq!(say, failed);
}

fn media(duration: f64, audio_index: Option<u32>) -> Media {
    Media {
        path: "a.mp3".into(),
        duration,
        local: true,
        transcript: true,
        audio_index,
    }
}

fn loaded(file: u64, duration: f64) -> Input<'static> {
    Input::Loaded {
        file,
        media: media(duration, Some(0)),
    }
}

#[test]
fn a_file_is_told_again_only_with_the_load_the_controller_counts() {
    let mut loads = Loads::default();
    loads.told(&loaded(1, 0.0));
    assert_eq!(loads.again(), Some(1));
    loads.told(&Input::Opening { file: 2 });
    assert_eq!(loads.again(), None, "another file is on its way");
    loads.told(&Input::Opening { file: 3 });
    loads.told(&Input::OpenRefused { loading: true });
    assert_eq!(loads.again(), None, "one is still on its way");
    loads.told(&Input::OpenRefused { loading: false });
    assert_eq!(loads.again(), Some(3), "the number of the refused one");
    loads.told(&Input::Closed { file: 4 });
    assert_eq!(loads.again(), Some(4));
}

#[test]
fn another_file_is_told_apart_from_the_same_one() {
    let mut loads = Loads::default();
    assert!(loads.told(&Input::Opening { file: 1 }));
    assert!(!loads.told(&loaded(1, 60.0)));
    assert!(!loads.told(&Input::Start));
    assert!(loads.told(&loaded(2, 0.0)), "the next file of a list");
    assert!(!loads.told(&loaded(2, 60.0)), "its length came later");
    assert!(loads.told(&Input::Closed { file: 3 }));
}

#[test]
fn only_a_late_length_and_another_stream_are_news() {
    let known = media(60.0, Some(0));
    assert_eq!(news(&known, 61.0, true, Some(0), Some(1)), None);
    assert_eq!(news(&known, 60.0, true, None, Some(1)), None);
    assert_eq!(
        news(&known, 60.0, true, Some(2), Some(1)),
        Some(News::Stream(2))
    );
    let unknown = media(0.0, Some(0));
    assert_eq!(
        news(&unknown, 60.0, true, Some(0), Some(1)),
        Some(News::Length(1))
    );
    assert_eq!(news(&unknown, 0.0, true, Some(0), Some(1)), None);
    assert_eq!(news(&unknown, 60.0, false, Some(0), Some(1)), None);
    assert_eq!(news(&unknown, 60.0, true, Some(0), None), None);
}

#[test]
fn the_chosen_language_is_in_the_settings_before_anything_else_is_done() {
    let mut settings = Settings::default();
    assert!(!keep_language(&mut settings, &[Action::Changed]));
    let actions = [Action::Changed, Action::KeepTranscriptLanguage("fr".into())];
    assert!(keep_language(&mut settings, &actions));
    assert_eq!(settings.transcript_language.as_deref(), Some("fr"));
}
