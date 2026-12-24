use super::*;

#[test]
fn a_percent_that_moves_is_said_once_and_a_notice_is_no_state() {
    let working = |p| Some(Message::Percent("transcript_working", p));
    let (say, said) = worth_saying(None, working(1));
    assert_eq!(say, working(1));
    let (say, said) = worth_saying(said, working(2));
    assert_eq!(say, None);

    let copied = Some(Message::Text("transcript_copied"));
    let (say, said) = worth_saying(said, copied);
    assert_eq!(say, None, "said when it shows");
    // The state that returns after the notice is not said again.
    let (say, said) = worth_saying(said, working(9));
    assert_eq!(say, None);

    let failed = Some(Message::Failed(lanterna_core::speech::run::Fail::Disk));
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

#[test]
fn a_file_is_told_again_only_with_the_load_the_controller_counts() {
    let mut loads = Loads::default();
    loads.told(&Input::Loaded {
        file: 1,
        media: media(0.0, Some(0)),
    });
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
