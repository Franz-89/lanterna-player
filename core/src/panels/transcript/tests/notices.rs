//! What Copy and Save say in the place of the state.

use super::*;
use crate::controls::notice::Severity;

const ALL: [(Notice, &str, Severity); 4] = [
    (Notice::Copied, "transcript_copied", Severity::Info),
    (
        Notice::CopyFailed,
        "transcript_copy_failed",
        Severity::Error,
    ),
    (Notice::Saved, "transcript_saved", Severity::Info),
    (
        Notice::SaveFailed,
        "transcript_save_failed",
        Severity::Error,
    ),
];

fn words(panel: &TranscriptPanel) -> Option<Message> {
    panel.message().map(|m| m.0)
}

#[test]
fn a_notice_takes_the_place_of_the_state_for_its_time() {
    let now = Instant::now();
    let all = lines(30);
    for (notice, id, severity) in ALL {
        let mut panel = panel(&all, Some(0), now);
        let list = panel.list_rect().h;
        assert_eq!(notice.severity(), severity);
        panel.show_notice(notice, now, &mut wrapped);
        assert_eq!(words(&panel), Some(Message::Text(id)));
        let (_, rect) = panel.message().unwrap();
        assert!(rect.y >= panel.list_rect().bottom() && rect.w >= 112.0);
        assert!(panel.needs_tick());
        assert_eq!(panel.next_tick(), Some(now + severity.hold()));
        // It stays through the changes of the state.
        update(&mut panel, &all, Some(1), now);
        assert_eq!(words(&panel), Some(Message::Text(id)));
        assert!(!panel.tick(
            now + severity.hold() - Duration::from_millis(1),
            &mut wrapped
        ));
        assert!(
            panel.tick(now + severity.hold(), &mut wrapped),
            "draw again"
        );
        assert_eq!(words(&panel), None);
        assert_eq!(panel.list_rect().h, list);
        assert!(!panel.needs_tick());
    }
}

#[test]
fn a_new_failure_takes_the_place_of_a_notice() {
    let now = Instant::now();
    let all = lines(3);
    let state = |status, translation| View {
        status,
        translation,
        ..view(&all, None)
    };
    let stopped = Status::Stopped { percent: 40 };
    let working = Status::Working {
        phase: Phase::Generating,
        percent: 40,
    };
    let translation_failed = Translation::Failed(TFail::Engine);
    let disk = Status::Failed(Fail::Disk);
    let cases = [
        (
            (stopped, Translation::None),
            (stopped, translation_failed),
            Message::TranslationFailed(TFail::Engine),
        ),
        (
            (stopped, Translation::None),
            (stopped, Translation::Failed(TFail::Unknown)),
            Message::Text("transcript_translation_failed"),
        ),
        (
            (working, Translation::None),
            (disk, Translation::None),
            Message::Failed(Fail::Disk),
        ),
    ];
    for (before, after, failure) in cases {
        let mut panel = TranscriptPanel::new(432.0, 160.0);
        panel.update(state(before.0, before.1), now, &mut wrapped);
        panel.show_notice(Notice::Copied, now, &mut wrapped);
        panel.update(state(after.0, after.1), now, &mut wrapped);
        assert_eq!(words(&panel), Some(failure));
        assert_eq!(panel.next_tick(), None, "the notice is gone");

        // The same failure said again is not a new one.
        panel.show_notice(Notice::Saved, now, &mut wrapped);
        panel.update(state(after.0, after.1), now, &mut wrapped);
        assert_eq!(words(&panel), Some(Message::Text("transcript_saved")));

        // Tried again and failed again while the notice shows: new again.
        panel.update(state(before.0, before.1), now, &mut wrapped);
        assert_eq!(words(&panel), Some(Message::Text("transcript_saved")));
        panel.update(state(after.0, after.1), now, &mut wrapped);
        assert_eq!(words(&panel), Some(failure));
    }
}

#[test]
fn the_list_stays_inside_when_a_pause_and_a_notice_end_together() {
    let now = Instant::now();
    let all = lines(100);
    // All the buttons on one row: the notice takes some of them to a second one.
    let v = View {
        translation: Translation::Ready,
        ..view(&all, Some(99))
    };
    let mut panel = TranscriptPanel::new(660.0, 160.0);
    panel.update(v, now, &mut wrapped);
    let height = panel.list_rect().h;
    panel.show_notice(Notice::SaveFailed, now, &mut wrapped);
    assert!(panel.list_rect().h < height);
    panel.scroll_by(panel.max_scroll(), now, &mut wrapped);
    // The playing line shows, so resuming moves nothing by itself.
    assert!(panel.tick(now + secs(60), &mut wrapped));
    assert_eq!(panel.list_rect().h, height);
    assert!(panel.scroll() <= panel.max_scroll(), "{}", panel.scroll());
}

#[test]
fn a_newer_notice_replaces_the_older_one() {
    let now = Instant::now();
    let mut panel = panel(&lines(3), None, now);
    panel.show_notice(Notice::SaveFailed, now, &mut wrapped);
    panel.show_notice(Notice::Copied, now + secs(1), &mut wrapped);
    assert_eq!(words(&panel), Some(Message::Text("transcript_copied")));
    let end = now + secs(1) + Severity::Info.hold();
    assert_eq!(panel.next_tick(), Some(end));
    assert!(panel.tick(end, &mut wrapped));
    assert_eq!(words(&panel), None);
}

#[test]
fn an_update_drops_a_notice_that_is_over() {
    let now = Instant::now();
    let mut panel = TranscriptPanel::new(432.0, 160.0);
    let empty = || View {
        status: Status::Empty,
        ..view(&[], None)
    };
    panel.update(empty(), now, &mut wrapped);
    panel.show_notice(Notice::Saved, now, &mut wrapped);
    assert_eq!(
        panel.message(),
        Some((Message::Text("transcript_saved"), panel.list_rect()))
    );
    panel.update(empty(), now + secs(60), &mut wrapped);
    assert_eq!(words(&panel), Some(Message::Text("transcript_empty")));
}

#[test]
fn a_new_file_drops_the_notice_and_the_place_in_the_list() {
    let now = Instant::now();
    let all = lines(100);
    let mut panel = panel(&all, Some(0), now);
    panel.scroll_by(600.0, now, &mut wrapped);
    panel.show_notice(Notice::Copied, now, &mut wrapped);
    panel.new_file();
    assert_eq!(panel.message(), None);
    assert!(!panel.needs_tick() && panel.is_empty());
    assert_eq!(
        (panel.width, panel.height, panel.scroll()),
        (432.0, 320.0, 0.0)
    );
}

#[test]
fn the_resume_of_following_and_a_notice_wait_together() {
    let now = Instant::now();
    let mut panel = panel(&lines(100), Some(0), now);
    panel.show_notice(Notice::SaveFailed, now, &mut wrapped);
    panel.scroll_by(600.0, now, &mut wrapped);
    assert_eq!(panel.next_tick(), Some(now + RESUME_AFTER));
    assert!(panel.tick(now + RESUME_AFTER, &mut wrapped));
    assert_eq!(panel.next_tick(), Some(now + Severity::Error.hold()));
    // Keys give no time: the pause is dated by the next tick, which must come soon.
    panel.key(PanelKey::Home, &mut wrapped);
    panel.key(PanelKey::End, &mut wrapped);
    assert!(panel.needs_tick());
    assert_eq!(panel.next_tick(), None);
}
