//! The countdown before the computer goes down, and who withdraws it.

use super::*;
use crate::media::sleep::{PowerAnswer, PowerChoice, read_power_answer};

/// A file whose timer ran out with this action; the player reported its pause.
fn asked(action: SleepAction) -> Rig {
    let mut r = Rig::plain();
    r.f.sleep_action = action;
    let out = r.run_out_the_timer(1);
    assert_eq!(
        out,
        [
            Effect::Pause,
            Effect::AskPower {
                id: 1,
                action,
                seconds: 30
            }
        ]
    );
    r.f.paused = true;
    r.state_changed();
    r.take();
    r
}

fn cancelled(id: u64) -> Vec<Fx> {
    vec![
        Effect::ClosePower { id },
        Effect::Notice(Notice::SleepCancelled),
    ]
}

#[test]
fn the_seconds_left_follow_the_clock() {
    let mut r = asked(SleepAction::Suspend);
    assert!(r.needs_clock());
    r.beats(3);
    assert!(r.take().is_empty());
    r.beat();
    assert_eq!(
        r.take(),
        [
            Effect::PowerSeconds {
                action: SleepAction::Suspend,
                seconds: 29
            },
            Effect::Notice(Notice::SleepIn {
                action: SleepAction::Suspend,
                seconds: 29
            })
        ]
    );
}

#[test]
fn the_deadline_closes_the_question_and_its_expired_answer_carries_the_action_out() {
    let mut r = asked(SleepAction::Shutdown);
    r.beats_until(200, |e| matches!(e, Effect::ClosePower { .. }));
    assert_eq!(
        r.s.power_answered(1, PowerAnswer::Expired),
        [Effect::RunPower(SleepAction::Shutdown)]
    );
    assert!(r.s.power_answered(1, PowerAnswer::Now).is_empty());
    assert!(!r.needs_clock());
}

#[test]
fn an_expired_answer_before_the_deadline_cancels() {
    let mut r = asked(SleepAction::Suspend);
    r.beats(8);
    assert_eq!(
        r.s.power_answered(1, PowerAnswer::Expired),
        [Effect::Notice(Notice::SleepCancelled)]
    );
}

#[test]
fn the_button_do_it_now_carries_the_action_out_at_once() {
    let mut r = asked(SleepAction::Suspend);
    r.beats(8);
    assert_eq!(
        r.s.power_answered(1, PowerAnswer::Now),
        [Effect::RunPower(SleepAction::Suspend)]
    );
}

#[test]
fn a_cancel_that_arrives_after_the_deadline_still_cancels() {
    let mut r = asked(SleepAction::Suspend);
    r.beats_until(200, |e| matches!(e, Effect::ClosePower { .. }));
    assert_eq!(
        r.s.power_answered(1, PowerAnswer::Cancelled),
        [Effect::Notice(Notice::SleepCancelled)]
    );
}

#[test]
fn an_escape_just_before_the_deadline_cancels_and_one_after_the_close_expires() {
    let mut r = asked(SleepAction::Suspend);
    let answer = read_power_answer(PowerChoice::Closed, false);
    assert_eq!(
        r.s.power_answered(1, answer),
        [Effect::Notice(Notice::SleepCancelled)]
    );
    let mut r = asked(SleepAction::Suspend);
    r.beats_until(200, |e| matches!(e, Effect::ClosePower { .. }));
    let answer = read_power_answer(PowerChoice::Closed, true);
    assert_eq!(
        r.s.power_answered(1, answer),
        [Effect::RunPower(SleepAction::Suspend)]
    );
}

#[test]
fn an_answer_with_an_old_id_is_ignored() {
    let mut r = asked(SleepAction::Suspend);
    assert!(r.s.power_answered(7, PowerAnswer::Now).is_empty());
    assert!(r.needs_clock());
    assert_eq!(
        r.s.power_answered(1, PowerAnswer::Now),
        [Effect::RunPower(SleepAction::Suspend)]
    );
}

#[test]
fn a_question_that_gives_no_answer_ends_as_cancelled_three_seconds_after_its_close() {
    let mut r = asked(SleepAction::Suspend);
    r.beats_until(200, |e| matches!(e, Effect::ClosePower { .. }));
    r.take();
    r.beats(11);
    assert!(r.take().is_empty());
    r.beat();
    assert_eq!(r.take(), cancelled(1));
    assert!(r.s.power_answered(1, PowerAnswer::Expired).is_empty());
    assert!(!r.needs_clock());
}

#[test]
fn an_action_the_system_cannot_do_is_not_started() {
    for action in [SleepAction::Suspend, SleepAction::Shutdown] {
        let mut r = Rig::plain();
        r.f.sleep_action = action;
        r.f.can_suspend = false;
        r.f.can_shutdown = false;
        let out = r.run_out_the_timer(1);
        assert_eq!(out, [Effect::Pause, Effect::Notice(Notice::PowerFailed)]);
        assert!(r.s.power_answered(1, PowerAnswer::Now).is_empty());
    }
    // Each action looks at its own permission.
    let mut r = Rig::plain();
    r.f.sleep_action = SleepAction::Shutdown;
    r.f.can_suspend = false;
    assert!(matches!(
        r.run_out_the_timer(1)[1],
        Effect::AskPower {
            action: SleepAction::Shutdown,
            ..
        }
    ));
}

#[test]
fn another_file_withdraws_the_countdown_but_the_preview_and_the_same_file_again_do_not() {
    let mut r = asked(SleepAction::Suspend);
    r.open_as(LOAD, &[], None);
    assert!(r.take().is_empty());
    r.s.preview_loaded(2);
    r.open_as(2, &[], None);
    assert!(r.take().is_empty());
    // The preview failed: the original is back under a third load.
    r.open_as(3, &[], None);
    assert!(r.take().is_empty());
    r.open_file(4, Path::new("/show/e2.mkv"), &[], None, None);
    assert_eq!(r.take(), cancelled(1));
}

#[test]
fn a_request_a_close_and_a_cast_withdraw_the_countdown() {
    let mut r = asked(SleepAction::Suspend);
    assert_eq!(r.s.file_requested(), cancelled(1));
    assert!(r.s.file_requested().is_empty());
    let mut r = asked(SleepAction::Suspend);
    assert_eq!(r.s.closed(), cancelled(1));
    let mut r = asked(SleepAction::Suspend);
    assert_eq!(r.s.cast_started(), cancelled(1));
    assert!(r.s.power_answered(1, PowerAnswer::Now).is_empty());
}

#[test]
fn only_off_withdraws_the_countdown_among_the_timer_settings() {
    let mut r = asked(SleepAction::Suspend);
    let out = r.s.set_sleep(SleepSetting::EndOfFile, &r.f);
    assert_eq!(
        out,
        [Effect::Notice(Notice::SleepSet(SleepSetting::EndOfFile))]
    );
    let out = r.s.set_sleep(SleepSetting::Off, &r.f);
    assert_eq!(
        out,
        [
            Effect::ClosePower { id: 1 },
            Effect::Notice(Notice::SleepCancelled),
            Effect::Notice(Notice::SleepSet(SleepSetting::Off))
        ]
    );
}

#[test]
fn a_second_countdown_gets_its_own_id() {
    let mut r = asked(SleepAction::Suspend);
    r.s.power_answered(1, PowerAnswer::Cancelled);
    r.f.paused = false;
    r.state_changed();
    let out = r.run_out_the_timer(1);
    assert!(matches!(out[1], Effect::AskPower { id: 2, .. }), "{out:?}");
}
