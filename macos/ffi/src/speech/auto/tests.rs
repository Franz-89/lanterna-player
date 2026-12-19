use super::*;

#[test]
fn an_explicit_opt_in_downloads_when_a_model_fits_and_says_why_when_none_does() {
    assert_eq!(
        enable_action(Some(TranslationModel::Light)),
        EnableAction::Start
    );
    assert_eq!(
        enable_action(Some(TranslationModel::Accurate)),
        EnableAction::Start
    );
    assert_eq!(enable_action(None), EnableAction::Unavailable);
}

#[test]
fn only_refusal_undoes_an_opt_in() {
    use EnableResult::*;
    for outcome in [
        TOutcome::Declined,
        TOutcome::Failed(TFail::Download(crate::speech::Fail::Disk)),
    ] {
        assert_eq!(enable_result(true, outcome, false, false), Disable);
        assert_eq!(enable_result(false, outcome, false, false), Done);
    }
    assert_eq!(
        enable_result(true, TOutcome::Cancelled, true, false),
        Disable
    );
    assert_eq!(
        enable_result(true, TOutcome::Cancelled, false, false),
        Pending
    );
    assert_eq!(enable_result(true, TOutcome::Cancelled, false, true), Done);
    for outcome in [
        TOutcome::Complete,
        TOutcome::UpTo,
        TOutcome::Failed(TFail::Engine),
    ] {
        assert_eq!(enable_result(true, outcome, false, false), Done);
    }
}

#[test]
fn runs_require_local_playback() {
    let local = Some("/Users/me/film.mkv");
    let remote = Some("https://example.org/film.mkv");
    assert!(available(true, false, local, local));
    assert!(!available(true, true, local, local));
    assert!(!available(false, false, local, local));
    assert!(!available(true, false, remote, remote));
    assert!(!available(true, false, local, None));
}

#[test]
fn feedback_begins_at_the_first_translation_phase() {
    let file = FileState::default();
    for phase in [
        TPhase::Preparing,
        TPhase::Downloading,
        TPhase::Starting,
        TPhase::Waiting,
    ] {
        assert!(!begins_feedback(phase, false, false));
    }
    assert!(!feedback_active(false, file));
    assert!(begins_feedback(TPhase::Translating, false, false));
    assert!(!begins_feedback(TPhase::Translating, true, false));
    assert!(!begins_feedback(TPhase::Translating, false, true));
    assert!(feedback_active(true, file));
    assert!(!feedback_active(
        true,
        FileState {
            took_over: true,
            ..file
        }
    ));
    assert!(select_produced(file, false, false)); // Cached text can arrive before the phase.
    assert!(select_produced(file, true, true));
    assert!(!select_produced(file, false, true));
}

#[test]
fn the_engine_is_ready_with_a_model_that_fits_and_every_file_on_the_disk() {
    for model in [TranslationModel::Light, TranslationModel::Accurate] {
        assert!(engine_ready(Some(model), false));
        assert!(!engine_ready(Some(model), true));
    }
    assert!(!engine_ready(None, false));
    assert!(!engine_ready(None, true));
}
