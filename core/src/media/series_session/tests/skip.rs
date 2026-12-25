//! The skip button: the offer, the automatic skip, its undo, and who owns the credits.

use super::*;
use crate::media::chapters::ChapterKind;

#[test]
fn a_chapter_that_can_be_skipped_is_offered_and_the_key_skips_it() {
    let mut r = Rig::episode();
    r.at(5.0);
    r.beat();
    assert_eq!(
        r.take(),
        [skip_fx(SkipShown::Offer(ChapterKind::Intro), None, true)]
    );
    let out = r.s.skip_now(&r.f);
    assert_eq!(
        out,
        [
            Effect::Seek {
                load: LOAD,
                target: 10.0
            },
            skip_fx(SkipShown::Hidden, None, false)
        ]
    );
    assert_eq!(r.s.skip_shown(), SkipShown::Hidden);
}

#[test]
fn the_offer_goes_away_when_the_position_leaves_the_chapter() {
    let mut r = Rig::episode();
    r.at(6.0);
    r.beat();
    r.take();
    r.at(20.0);
    r.beat();
    assert_eq!(r.take(), [skip_fx(SkipShown::Hidden, None, false)]);
}

#[test]
fn the_skip_key_outside_a_chapter_says_there_is_nothing_to_skip() {
    let mut r = Rig::episode();
    r.at(20.0);
    r.beat();
    assert_eq!(r.s.skip_now(&r.f), [Effect::Notice(Notice::NothingToSkip)]);
}

#[test]
fn never_offers_nothing() {
    let mut r = Rig::new();
    r.f.skip_mode = crate::settings::SkipMode::Never;
    r.open(&show_chapters(), None);
    r.take();
    r.at(5.0);
    r.beats(8);
    assert!(r.take().is_empty());
}

#[test]
fn the_automatic_skip_counts_whole_seconds_then_seeks_and_offers_the_undo() {
    let mut r = Rig::new();
    r.f.skip_mode = crate::settings::SkipMode::Auto;
    r.open(&show_chapters(), None);
    r.take();
    r.at(5.0);
    r.beats(12);
    assert_eq!(
        skip_views(&r.take()),
        [
            (SkipShown::Offer(ChapterKind::Intro), Some(3)),
            (SkipShown::Offer(ChapterKind::Intro), Some(2)),
            (SkipShown::Offer(ChapterKind::Intro), Some(1)),
        ]
    );
    r.beat();
    assert_eq!(
        r.take(),
        [
            Effect::Seek {
                load: LOAD,
                target: 10.0
            },
            skip_fx(SkipShown::Undo(ChapterKind::Intro), None, false)
        ]
    );
    // The undo stays for a while, then goes away by itself.
    r.at(10.0);
    r.beats(20);
    assert!(seeks(&r.take()).is_empty());
    assert_eq!(r.s.skip_shown(), SkipShown::Undo(ChapterKind::Intro));
    r.beats(20);
    assert_eq!(r.s.skip_shown(), SkipShown::Hidden);
}

#[test]
fn an_undone_automatic_skip_is_only_offered_afterwards() {
    let mut r = Rig::new();
    r.f.skip_mode = crate::settings::SkipMode::Auto;
    r.open(&show_chapters(), None);
    r.at(5.0);
    r.beats(13);
    r.take();
    r.at(10.0);
    r.beat();
    let out = r.s.skip_now(&r.f);
    assert_eq!(
        out,
        [
            Effect::Seek {
                load: LOAD,
                target: 5.0
            },
            skip_fx(SkipShown::Hidden, None, false)
        ]
    );
    r.at(5.0);
    r.beats(40);
    let out = r.take();
    assert!(seeks(&out).is_empty(), "{out:?}");
    assert_eq!(
        skip_views(&out),
        [(SkipShown::Offer(ChapterKind::Intro), None)]
    );
}

#[test]
fn time_the_buttons_are_hidden_does_not_count_towards_the_automatic_skip() {
    let mut r = Rig::new();
    r.f.skip_mode = crate::settings::SkipMode::Auto;
    r.open(&show_chapters(), None);
    r.take();
    r.at(5.0);
    r.beats(4);
    r.take();
    r.f.overlay_open = true;
    r.beats(40);
    assert!(seeks(&r.take()).is_empty());
    r.f.overlay_open = false;
    r.beat();
    let out = r.take();
    assert!(seeks(&out).is_empty(), "{out:?}");
    assert_eq!(
        skip_views(&out),
        [(SkipShown::Offer(ChapterKind::Intro), Some(2))]
    );
}

#[test]
fn time_spent_paused_does_not_count_towards_the_automatic_skip() {
    let mut r = Rig::new();
    r.f.skip_mode = crate::settings::SkipMode::Auto;
    r.open(&show_chapters(), None);
    r.take();
    r.at(5.0);
    r.beats(4);
    r.f.paused = true;
    r.state_changed();
    r.beats(40);
    assert!(seeks(&r.take()).is_empty());
    r.f.paused = false;
    r.state_changed();
    let n = r.beats_until(30, |e| matches!(e, Effect::Seek { .. }));
    assert!(n >= 8, "the seek came after {n} beats");
}

#[test]
fn the_countdown_owns_the_credits_so_the_key_skips_nothing_before_and_after_it_shows() {
    let mut r = Rig::episode();
    r.at(31.0);
    // Before the first beat the button is not shown yet, but the countdown is due.
    assert_eq!(r.s.skip_now(&r.f), [Effect::Notice(Notice::NothingToSkip)]);
    r.beat();
    assert!(r.s.next_shown());
    assert!(skip_views(&r.take()).is_empty());
    assert_eq!(r.s.skip_now(&r.f), [Effect::Notice(Notice::NothingToSkip)]);
}

#[test]
fn credits_are_skipped_when_no_countdown_owns_them() {
    let mut r = Rig::new();
    r.open(&credits_only(), None);
    r.take();
    r.at(31.0);
    r.beat();
    assert_eq!(
        skip_views(&r.take()),
        [(SkipShown::Offer(ChapterKind::Credits), None)]
    );
    let out = r.s.skip_now(&r.f);
    assert_eq!(seeks(&out), [40.0]);
}

#[test]
fn the_credits_are_not_skipped_by_themselves_while_the_countdown_runs() {
    let mut r = Rig::new();
    r.f.skip_mode = crate::settings::SkipMode::Auto;
    r.open(&credits_only(), Some(FOLLOWING));
    r.take();
    r.at(31.0);
    r.beats(30);
    let out = r.take();
    assert!(seeks(&out).is_empty(), "{out:?}");
    assert!(skip_views(&out).is_empty());
}

#[test]
fn the_skip_key_and_the_buttons_do_nothing_while_a_tv_plays() {
    let mut r = Rig::episode();
    r.at(5.0);
    r.beat();
    r.take();
    r.f.casting = true;
    assert_eq!(r.s.skip_now(&r.f), [Effect::Notice(Notice::NothingToSkip)]);
    r.beat();
    assert_eq!(r.take(), [skip_fx(SkipShown::Hidden, None, false)]);
}
