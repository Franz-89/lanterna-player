use super::*;

#[test]
fn end_session_flags_decide_the_action() {
    assert_eq!(end_session_action(0), EndSessionAction::Save);
    assert_eq!(end_session_action(0x8000_0000), EndSessionAction::Save);
    assert_eq!(
        end_session_action(ENDSESSION_CLOSEAPP),
        EndSessionAction::SaveAndClose
    );
    assert_eq!(
        end_session_action(ENDSESSION_CLOSEAPP | 0x8000_0000),
        EndSessionAction::SaveAndClose
    );
}

#[test]
fn deferred_work_is_kept_until_taken_and_then_cleared() {
    assert_eq!(take_deferred(), 0);
    defer(DEFER_CORE);
    defer(DEFER_SIZE);
    defer_end_session(ENDSESSION_CLOSEAPP);
    assert_eq!(take_deferred(), DEFER_CORE | DEFER_SIZE | DEFER_END_SESSION);
    assert_eq!(take_deferred(), 0);
    assert_eq!(DEFERRED_END_SESSION.with(Cell::get), ENDSESSION_CLOSEAPP);
}

fn fit(forced: bool) -> VideoFit {
    VideoFit {
        size: (1280, 720),
        center_on_monitor: false,
        forced,
    }
}

#[test]
fn a_fit_is_forced_by_audio_or_by_a_forced_pending_fit_only() {
    assert!(forced_fit(None, true));
    assert!(forced_fit(Some(fit(true)), false));
    assert!(!forced_fit(Some(fit(false)), false));
    assert!(!forced_fit(None, false));
}

#[test]
fn a_maximised_window_is_remembered_while_an_ordinary_fit_waits() {
    assert!(geometry_is_the_users(None));
    assert!(geometry_is_the_users(Some(fit(false))));
    assert!(!geometry_is_the_users(Some(fit(true))));
}

#[test]
fn a_fit_that_cannot_run_now_waits_and_one_not_wanted_is_dropped() {
    assert_eq!(fit_action(true, true), FitAction::Apply);
    assert_eq!(fit_action(true, false), FitAction::Defer);
    assert_eq!(fit_action(false, true), FitAction::Drop);
    assert_eq!(fit_action(false, false), FitAction::Drop);
}

#[test]
fn every_timer_has_a_number_of_its_own() {
    let mut numbers = crate::app::ALL_TIMERS.to_vec();
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), crate::app::ALL_TIMERS.len());
}
