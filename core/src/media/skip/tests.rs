use super::*;
use crate::media::chapters::ChapterKind;

fn intro() -> SkipSegment {
    SkipSegment {
        kind: ChapterKind::Intro,
        start: 60.0,
        end: 150.0,
    }
}

fn tracker(mode: SkipMode) -> SkipTracker {
    SkipTracker::new(
        vec![
            intro(),
            SkipSegment {
                kind: ChapterKind::Credits,
                start: 1300.0,
                end: 1400.0,
            },
        ],
        mode,
    )
}

#[test]
fn ask_offers_the_range_for_its_whole_length() {
    let mut t = tracker(SkipMode::Ask);
    assert_eq!(t.update(10.0, 0), SkipView::default());
    assert_eq!(t.update(59.8, 100).offer, Some(intro()));
    assert_eq!(t.update(100.0, 40_000).offer, Some(intro()));
    assert_eq!(t.update(149.0, 90_000).offer, Some(intro()));
    assert_eq!(t.update(149.6, 90_600).offer, None);
    assert_eq!(t.update(200.0, 100_000).offer, None);
}

#[test]
fn never_offers_nothing() {
    let mut t = tracker(SkipMode::Never);
    assert_eq!(t.update(100.0, 0), SkipView::default());
    assert_eq!(t.update(100.0, 60_000), SkipView::default());
    // The key still works.
    assert_eq!(t.skip(100.0), Some(150.0));
}

#[test]
fn skipping_by_hand_goes_to_the_end_and_is_not_offered_again() {
    let mut t = tracker(SkipMode::Ask);
    t.update(70.0, 0);
    assert_eq!(t.skip(70.0), Some(150.0));
    assert_eq!(t.update(70.0, 10).offer, None);
    assert_eq!(t.skip(10.0), None);
    // The second range is still offered.
    assert!(t.update(1301.0, 20).offer.is_some());
}

#[test]
fn auto_waits_three_seconds_then_skips_and_allows_undo() {
    let mut t = tracker(SkipMode::Auto);
    let v = t.update(60.0, 1_000);
    assert_eq!(v.offer, Some(intro()));
    assert_eq!(v.auto_in_ms, Some(3_000));
    assert_eq!(t.update(61.0, 3_000).auto_in_ms, Some(1_000));
    let v = t.update(63.0, 4_000);
    assert_eq!(v.seek_to, Some(150.0));
    assert_eq!(v.undo_to, Some(60.0));
    assert_eq!(v.offer, None);
    // After the seek the position is outside the range; the undo stays for 8 s.
    assert_eq!(t.update(150.2, 5_000).undo_to, Some(60.0));
    assert_eq!(t.update(155.0, 12_001).undo_to, None);
}

#[test]
fn undo_returns_to_the_start_and_only_offers_the_button() {
    let mut t = tracker(SkipMode::Auto);
    t.update(60.0, 0);
    t.update(63.0, 3_000);
    assert_eq!(t.undo(), Some(60.0));
    assert_eq!(t.undo(), None);
    let v = t.update(60.0, 4_000);
    assert_eq!(v.offer, Some(intro()));
    assert_eq!(v.auto_in_ms, None);
    assert_eq!(t.update(100.0, 60_000).seek_to, None);
}

#[test]
fn leaving_and_entering_again_restarts_the_wait() {
    let mut t = tracker(SkipMode::Auto);
    t.update(60.0, 0);
    t.update(70.0, 2_000);
    t.update(20.0, 2_500);
    assert_eq!(t.update(60.0, 3_000).auto_in_ms, Some(3_000));
}

#[test]
fn a_manual_skip_is_never_repeated_by_auto() {
    let mut t = tracker(SkipMode::Auto);
    t.update(60.0, 0);
    assert_eq!(t.skip(61.0), Some(150.0));
    // The user seeks back into the range: it is left alone.
    assert_eq!(t.update(61.0, 10_000), SkipView::default());
}

#[test]
fn auto_does_not_wait_while_paused_or_held() {
    let mut t = tracker(SkipMode::Auto);
    t.update(60.0, 0);
    t.set_paused(true);
    assert_eq!(t.update(61.0, 10_000).seek_to, None);
    assert_eq!(t.update(61.0, 20_000).auto_in_ms, Some(3_000));
    t.set_paused(false);
    assert_eq!(t.update(61.0, 22_000).auto_in_ms, Some(1_000));
    t.hold(60_000);
    assert_eq!(t.update(62.0, 60_500).auto_in_ms, Some(500));
}

#[test]
fn a_range_added_later_is_offered_unless_a_chapter_covers_it() {
    let chapter = SkipSegment {
        kind: ChapterKind::Recap,
        start: 0.0,
        end: 30.0,
    };
    let intro = SkipSegment {
        kind: ChapterKind::Intro,
        start: 60.0,
        end: 140.0,
    };
    let mut tracker = SkipTracker::new(vec![chapter], SkipMode::Ask);
    assert!(tracker.add_segment(intro));
    assert!(!tracker.add_segment(SkipSegment {
        start: 20.0,
        end: 50.0,
        ..intro
    }));
    assert_eq!(tracker.update(70.0, 0).offer, Some(intro));
    assert_eq!(tracker.skip(70.0), Some(140.0));
}

fn segment(kind: ChapterKind, start: f64) -> SkipSegment {
    SkipSegment {
        kind,
        start,
        end: start + 90.0,
    }
}

#[test]
fn the_end_kinds_are_credits_and_preview() {
    assert!(ChapterKind::Credits.is_end());
    assert!(ChapterKind::Preview.is_end());
    assert!(!ChapterKind::Intro.is_end());
    assert!(!ChapterKind::Recap.is_end());
}

#[test]
fn start_chapters_never_yield_to_the_next_episode() {
    for kind in [ChapterKind::Intro, ChapterKind::Recap] {
        assert!(!end_skip_yields_to_next(
            segment(kind, 1300.0),
            1400.0,
            true,
            true
        ));
        assert!(!undo_yields_to_next(kind, true));
    }
}

#[test]
fn an_end_chapter_yields_while_the_button_is_shown() {
    for kind in [ChapterKind::Credits, ChapterKind::Preview] {
        assert!(end_skip_yields_to_next(
            segment(kind, 1300.0),
            1400.0,
            true,
            false
        ));
        // Shown wins even for a chapter in the first half.
        assert!(end_skip_yields_to_next(
            segment(kind, 10.0),
            1400.0,
            true,
            false
        ));
        assert!(undo_yields_to_next(kind, true));
        assert!(!undo_yields_to_next(kind, false));
    }
}

#[test]
fn an_end_chapter_yields_before_the_button_shows_only_when_autoplay_is_eligible_in_the_second_half()
{
    let credits = |start| segment(ChapterKind::Credits, start);
    assert!(end_skip_yields_to_next(
        credits(1300.0),
        1400.0,
        false,
        true
    ));
    assert!(end_skip_yields_to_next(credits(700.0), 1400.0, false, true));
    assert!(!end_skip_yields_to_next(
        credits(699.0),
        1400.0,
        false,
        true
    ));
    assert!(!end_skip_yields_to_next(
        credits(1300.0),
        1400.0,
        false,
        false
    ));
    assert!(!end_skip_yields_to_next(credits(1300.0), 0.0, false, true));
    assert!(!end_skip_yields_to_next(
        credits(1300.0),
        f64::NAN,
        false,
        true
    ));
    assert!(!end_skip_yields_to_next(
        credits(1300.0),
        f64::INFINITY,
        false,
        true
    ));
}
