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
        r.s.power_answered(1, PowerAnswer::Expired, &r.f),
        [Effect::RunPower(SleepAction::Shutdown)]
    );
    assert!(r.s.power_answered(1, PowerAnswer::Now, &r.f).is_empty());
    assert!(!r.needs_clock());
}

#[test]
fn an_expired_answer_before_the_deadline_cancels() {
    let mut r = asked(SleepAction::Suspend);
    r.beats(8);
    assert_eq!(
        r.s.power_answered(1, PowerAnswer::Expired, &r.f),
        [Effect::Notice(Notice::SleepCancelled)]
    );
}

#[test]
fn the_button_do_it_now_carries_the_action_out_at_once() {
    let mut r = asked(SleepAction::Suspend);
    r.beats(8);
    assert_eq!(
        r.s.power_answered(1, PowerAnswer::Now, &r.f),
        [Effect::RunPower(SleepAction::Suspend)]
    );
}

#[test]
fn a_cancel_that_arrives_after_the_deadline_still_cancels() {
    let mut r = asked(SleepAction::Suspend);
    r.beats_until(200, |e| matches!(e, Effect::ClosePower { .. }));
    assert_eq!(
        r.s.power_answered(1, PowerAnswer::Cancelled, &r.f),
        [Effect::Notice(Notice::SleepCancelled)]
    );
}

#[test]
fn an_escape_just_before_the_deadline_cancels_and_one_after_the_close_expires() {
    let mut r = asked(SleepAction::Suspend);
    let answer = read_power_answer(PowerChoice::Closed, false);
    assert_eq!(
        r.s.power_answered(1, answer, &r.f),
        [Effect::Notice(Notice::SleepCancelled)]
    );
    let mut r = asked(SleepAction::Suspend);
    r.beats_until(200, |e| matches!(e, Effect::ClosePower { .. }));
    let answer = read_power_answer(PowerChoice::Closed, true);
    assert_eq!(
        r.s.power_answered(1, answer, &r.f),
        [Effect::RunPower(SleepAction::Suspend)]
    );
}

#[test]
fn an_answer_with_an_old_id_is_ignored() {
    let mut r = asked(SleepAction::Suspend);
    assert!(r.s.power_answered(7, PowerAnswer::Now, &r.f).is_empty());
    assert!(r.needs_clock());
    assert_eq!(
        r.s.power_answered(1, PowerAnswer::Now, &r.f),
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
    assert!(r.s.power_answered(1, PowerAnswer::Expired, &r.f).is_empty());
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
        assert!(r.s.power_answered(1, PowerAnswer::Now, &r.f).is_empty());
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
    assert!(r.s.power_answered(1, PowerAnswer::Now, &r.f).is_empty());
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
    r.s.power_answered(1, PowerAnswer::Cancelled, &r.f);
    r.f.paused = false;
    r.state_changed();
    let out = r.run_out_the_timer(1);
    assert!(matches!(out[1], Effect::AskPower { id: 2, .. }), "{out:?}");
}

// ------------------------------------------------------------------------ a batch of conversions

const WAITS: Fx = Effect::Notice(Notice::SleepWaitsForConversion);

fn question(id: u64) -> Fx {
    Effect::AskPower {
        id,
        action: SleepAction::Shutdown,
        seconds: 30,
    }
}

/// The timer set to shut down ran out while a batch runs; the player reported its pause.
fn waiting() -> Rig {
    let mut r = Rig::plain();
    r.f.sleep_action = SleepAction::Shutdown;
    r.f.converting = true;
    let out = r.run_out_the_timer(1);
    assert_eq!(out, [Effect::Pause, WAITS]);
    r.f.paused = true;
    r.state_changed();
    r.take();
    r
}

/// The batch ends and time passes: nothing asks or shuts down.
fn batch_ends_and_nothing_happens(r: &mut Rig) {
    r.f.converting = false;
    r.beats(200);
    let out = r.take();
    assert!(
        !out.iter()
            .any(|e| matches!(e, Effect::AskPower { .. } | Effect::RunPower(_))),
        "{out:?}"
    );
}

#[test]
fn a_shutdown_waits_for_the_batch_and_then_asks_with_the_full_time() {
    let mut r = waiting();
    r.beats(2_000);
    assert!(r.take().is_empty(), "one notice only");
    assert!(r.needs_clock());
    r.f.converting = false;
    r.beat();
    assert_eq!(r.take(), [question(1)]);
    // The 30 s start here.
    assert_eq!(
        r.beats_until(200, |e| matches!(e, Effect::ClosePower { .. })),
        120
    );
    assert_eq!(
        r.s.power_answered(1, PowerAnswer::Expired, &r.f),
        [Effect::RunPower(SleepAction::Shutdown)]
    );
}

#[test]
fn a_batch_that_ended_before_the_timer_changes_nothing() {
    let mut r = Rig::plain();
    r.f.sleep_action = SleepAction::Shutdown;
    r.f.converting = true;
    r.beats(4);
    r.f.converting = false;
    assert_eq!(r.run_out_the_timer(1), [Effect::Pause, question(1)]);
}

#[test]
fn a_batch_started_while_the_question_is_open_closes_it_and_waits_again() {
    let mut r = asked(SleepAction::Shutdown);
    r.beats(40);
    r.take();
    r.f.converting = true;
    r.beat();
    assert_eq!(r.take(), [Effect::ClosePower { id: 1 }, WAITS]);
    // The answer of the closed question does nothing.
    for answer in [
        PowerAnswer::Now,
        PowerAnswer::Expired,
        PowerAnswer::Cancelled,
    ] {
        assert!(r.s.power_answered(1, answer, &r.f).is_empty());
    }
    r.beats(400);
    assert!(r.take().is_empty());
    r.f.converting = false;
    r.beat();
    assert_eq!(r.take(), [question(2)]);
    assert!(r.s.power_answered(1, PowerAnswer::Now, &r.f).is_empty());
    assert_eq!(
        r.s.power_answered(2, PowerAnswer::Now, &r.f),
        [Effect::RunPower(SleepAction::Shutdown)]
    );
}

#[test]
fn a_batch_running_at_the_end_of_the_countdown_keeps_the_computer_on() {
    let mut r = asked(SleepAction::Shutdown);
    r.beats(119);
    r.take();
    r.f.converting = true;
    r.beat();
    assert_eq!(r.take(), [Effect::ClosePower { id: 1 }, WAITS]);
    assert!(r.s.power_answered(1, PowerAnswer::Expired, &r.f).is_empty());
}

#[test]
fn what_cancels_the_countdown_cancels_the_waiting() {
    let said = [Effect::Notice(Notice::SleepCancelled)];
    let mut r = waiting();
    assert_eq!(r.s.file_requested(), said);
    batch_ends_and_nothing_happens(&mut r);
    let mut r = waiting();
    assert_eq!(r.s.closed(), said);
    batch_ends_and_nothing_happens(&mut r);
    let mut r = waiting();
    assert_eq!(r.s.cast_started(), said);
    batch_ends_and_nothing_happens(&mut r);
    let mut r = waiting();
    r.open_file(4, Path::new("/show/e2.mkv"), &[], None, None);
    assert_eq!(r.take(), said);
    batch_ends_and_nothing_happens(&mut r);
    let mut r = waiting();
    assert_eq!(
        r.s.set_sleep(SleepSetting::Off, &r.f),
        [
            Effect::Notice(Notice::SleepCancelled),
            Effect::Notice(Notice::SleepSet(SleepSetting::Off))
        ]
    );
    batch_ends_and_nothing_happens(&mut r);
}

#[test]
fn resuming_playback_cancels_the_waiting() {
    let mut r = waiting();
    r.f.paused = false;
    assert_eq!(r.state_changed(), [Effect::Notice(Notice::SleepCancelled)]);
    r.f.paused = true;
    r.state_changed();
    r.take();
    batch_ends_and_nothing_happens(&mut r);
    // Seen by the clock, in the very beat the batch ends.
    let mut r = waiting();
    r.f.paused = false;
    r.f.converting = false;
    r.beat();
    assert_eq!(r.take(), [Effect::Notice(Notice::SleepCancelled)]);
    batch_ends_and_nothing_happens(&mut r);
}

#[test]
fn a_new_timer_replaces_the_waiting_with_only_its_own_notice() {
    for setting in [SleepSetting::Minutes(30), SleepSetting::EndOfFile] {
        let mut r = waiting();
        assert_eq!(
            r.s.set_sleep(setting, &r.f),
            [Effect::Notice(Notice::SleepSet(setting))]
        );
        batch_ends_and_nothing_happens(&mut r);
    }
    // The new timer counts alone and waits in its turn.
    let mut r = waiting();
    assert_eq!(r.run_out_the_timer(1), [WAITS]);
    r.f.converting = false;
    r.beat();
    assert_eq!(r.take(), [question(1)]);
}

#[test]
fn a_suspend_does_not_wait_for_a_batch() {
    let mut r = Rig::plain();
    r.f.converting = true;
    r.f.sleep_action = SleepAction::Suspend;
    assert!(matches!(
        r.run_out_the_timer(1)[..],
        [
            Effect::Pause,
            Effect::AskPower {
                action: SleepAction::Suspend,
                ..
            }
        ]
    ));
    r.beats(8);
    assert!(
        !r.take()
            .iter()
            .any(|e| matches!(e, Effect::ClosePower { .. }))
    );
}

#[test]
fn a_computer_that_cannot_shut_down_says_so_at_once_during_a_batch() {
    let mut r = Rig::plain();
    r.f.sleep_action = SleepAction::Shutdown;
    r.f.converting = true;
    r.f.can_shutdown = false;
    assert_eq!(
        r.run_out_the_timer(1),
        [Effect::Pause, Effect::Notice(Notice::PowerFailed)]
    );
    r.f.paused = true;
    r.state_changed();
    batch_ends_and_nothing_happens(&mut r);
}

#[test]
fn a_reload_of_the_same_file_keeps_the_waiting() {
    let mut r = waiting();
    r.s.preview_loaded(2);
    r.open_as(2, &[], None);
    r.open_as(3, &[], None);
    assert!(r.take().is_empty());
    r.f.converting = false;
    r.beat();
    assert_eq!(r.take(), [question(1)]);
}

#[test]
fn the_end_of_the_file_stays_there_while_the_shutdown_waits() {
    let mut r = Rig::plain();
    r.f.sleep_action = SleepAction::Shutdown;
    r.f.converting = true;
    r.f.selection = true;
    r.s.set_sleep(SleepSetting::EndOfFile, &r.f);
    r.take();
    r.at(40.0);
    r.f.eof_reached = true;
    // The end is reported before the pause that `keep-open` brings with it.
    let (end, out) = r.file_ended(None);
    assert_eq!(end, FileEnd::Stop);
    assert_eq!(out, [Effect::Pause, WAITS]);
    assert!(r.needs_clock());
    r.f.paused = true;
    r.state_changed();
    r.take();
    assert_eq!(r.file_ended(None).0, FileEnd::Stop);
    r.beats(40);
    assert!(r.take().is_empty());
    r.f.converting = false;
    r.beat();
    assert_eq!(r.take(), [question(1)]);
}

#[test]
fn pause_and_close_do_not_look_at_a_batch() {
    let mut r = Rig::plain();
    r.f.converting = true;
    assert_eq!(
        r.run_out_the_timer(1),
        [Effect::Pause, Effect::Notice(Notice::SleepPaused)]
    );
    let mut r = Rig::plain();
    r.f.converting = true;
    r.f.sleep_action = SleepAction::Close;
    assert!(r.run_out_the_timer(1).ends_with(&[Effect::Close]));
}

// ------------------------------------------------------------- a missed deadline and a changed action

fn runs(fx: &[Fx]) -> bool {
    fx.iter().any(|e| matches!(e, Effect::RunPower(_)))
}

#[test]
fn a_deadline_missed_by_more_than_the_grace_never_shuts_down() {
    let mut r = asked(SleepAction::Shutdown);
    r.f.now_ms += 3_600_000;
    r.beat();
    assert_eq!(r.take(), cancelled(1));
    assert!(r.s.power_answered(1, PowerAnswer::Expired, &r.f).is_empty());
    assert!(!r.s.power_pending());
    // Also with a batch running: the user is back, nothing is left to wait for.
    let mut r = asked(SleepAction::Shutdown);
    r.f.converting = true;
    r.f.now_ms += 3_600_000;
    r.beat();
    assert_eq!(r.take(), cancelled(1));
    batch_ends_and_nothing_happens(&mut r);
}

#[test]
fn a_deadline_seen_within_the_grace_still_closes_the_question() {
    let mut r = asked(SleepAction::Suspend);
    // With the beat itself: exactly the grace after the deadline.
    r.f.now_ms += 33_000 - TICK_MS;
    r.beat();
    assert_eq!(r.take(), [Effect::ClosePower { id: 1 }]);
}

#[test]
fn an_expired_answer_that_arrives_long_after_the_deadline_cancels() {
    let mut r = asked(SleepAction::Shutdown);
    r.beats_until(200, |e| matches!(e, Effect::ClosePower { .. }));
    r.f.now_ms += 3_600_000;
    assert_eq!(
        r.s.power_answered(1, PowerAnswer::Expired, &r.f),
        [Effect::Notice(Notice::SleepCancelled)]
    );
}

#[test]
fn an_action_is_pending_while_a_question_is_open_or_a_shutdown_waits() {
    assert!(!Rig::plain().s.power_pending());
    for action in [SleepAction::Suspend, SleepAction::Shutdown] {
        for answer in [PowerAnswer::Now, PowerAnswer::Cancelled] {
            let mut r = asked(action);
            assert!(r.s.power_pending());
            r.s.power_answered(1, answer, &r.f);
            assert!(!r.s.power_pending());
        }
    }
    let mut r = waiting();
    assert!(r.s.power_pending());
    r.f.converting = false;
    r.beat();
    assert!(r.s.power_pending());
}

#[test]
fn another_action_chosen_while_waiting_cancels_the_waiting() {
    let said = [Effect::Notice(Notice::SleepCancelled)];
    for action in [SleepAction::Pause, SleepAction::Close, SleepAction::Suspend] {
        // Seen by the clock.
        let mut r = waiting();
        r.f.sleep_action = action;
        r.beat();
        assert_eq!(r.take(), said);
        batch_ends_and_nothing_happens(&mut r);
        // Told by the app.
        let mut r = waiting();
        r.f.sleep_action = action;
        assert_eq!(r.s.settings_changed(&r.f), said);
        batch_ends_and_nothing_happens(&mut r);
        // In the very beat the batch ends.
        let mut r = waiting();
        r.f.sleep_action = action;
        r.f.converting = false;
        r.beat();
        assert_eq!(r.take(), said);
    }
}

#[test]
fn shut_down_chosen_again_keeps_the_waiting() {
    let mut r = waiting();
    assert!(r.s.settings_changed(&r.f).is_empty());
    r.beat();
    r.f.converting = false;
    r.beat();
    assert_eq!(r.take(), [question(1)]);
}

#[test]
fn a_batch_during_the_question_after_the_action_changed_cancels_at_once() {
    let mut r = asked(SleepAction::Shutdown);
    r.f.sleep_action = SleepAction::Pause;
    // Without a batch the open question stays.
    assert!(r.s.settings_changed(&r.f).is_empty());
    r.beats(2);
    assert!(r.take().is_empty());
    r.f.converting = true;
    r.beat();
    assert_eq!(r.take(), cancelled(1));
    batch_ends_and_nothing_happens(&mut r);
}

#[test]
fn an_answer_that_would_shut_down_over_a_batch_goes_back_to_waiting() {
    for answer in [PowerAnswer::Now, PowerAnswer::Expired] {
        let mut r = asked(SleepAction::Shutdown);
        r.beats_until(200, |e| matches!(e, Effect::ClosePower { .. }));
        r.take();
        r.f.converting = true;
        assert_eq!(r.s.power_answered(1, answer, &r.f), [WAITS]);
        assert!(r.s.power_pending() && r.needs_clock());
        r.f.converting = false;
        r.beat();
        let out = r.take();
        assert_eq!(out, [question(2)]);
        assert!(!runs(&out));
    }
    // A cancel is a cancel.
    let mut r = asked(SleepAction::Shutdown);
    r.f.converting = true;
    assert_eq!(
        r.s.power_answered(1, PowerAnswer::Cancelled, &r.f),
        [Effect::Notice(Notice::SleepCancelled)]
    );
    // The action changed meanwhile: nothing to wait for.
    let mut r = asked(SleepAction::Shutdown);
    r.f.converting = true;
    r.f.sleep_action = SleepAction::Pause;
    assert_eq!(
        r.s.power_answered(1, PowerAnswer::Now, &r.f),
        [Effect::Notice(Notice::SleepCancelled)]
    );
    // A suspend does not wait.
    let mut r = asked(SleepAction::Suspend);
    r.f.converting = true;
    assert_eq!(
        r.s.power_answered(1, PowerAnswer::Now, &r.f),
        [Effect::RunPower(SleepAction::Suspend)]
    );
}
