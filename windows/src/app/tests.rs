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
