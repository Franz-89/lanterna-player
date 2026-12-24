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
