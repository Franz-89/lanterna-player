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
