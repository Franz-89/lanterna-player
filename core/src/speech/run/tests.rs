use super::*;

#[test]
fn the_models_are_busy_only_while_work_uses_them() {
    assert!(!models_busy(None, None));
    for phase in [
        Phase::Preparing,
        Phase::Downloading(Part::Model),
        Phase::Generating,
    ] {
        assert!(models_busy(Some(phase), None), "{phase:?}");
    }
    for phase in [
        TPhase::Preparing,
        TPhase::Downloading,
        TPhase::Starting,
        TPhase::Translating,
    ] {
        assert!(models_busy(None, Some(phase)), "{phase:?}");
    }
    // A run that only waits is stopped for the deletion.
    assert!(!models_busy(Some(Phase::Waiting), Some(TPhase::Waiting)));
}

#[test]
fn a_failed_installation_keeps_its_reason_and_a_cancelled_one_is_no_failure() {
    for (error, fail) in [
        (InstallError::Unavailable, Fail::Unavailable),
        (InstallError::Network, Fail::Network),
        (InstallError::Disk, Fail::Disk),
        (InstallError::Corrupt, Fail::Corrupt),
        (InstallError::Extract, Fail::Extract),
    ] {
        assert_eq!(Outcome::from(error), Outcome::Failed(fail));
        assert_eq!(
            TOutcome::from(error),
            TOutcome::Failed(TFail::Download(fail))
        );
    }
    assert_eq!(Outcome::from(InstallError::Cancelled), Outcome::Cancelled);
    assert_eq!(TOutcome::from(InstallError::Cancelled), TOutcome::Cancelled);
}

#[test]
fn a_panic_becomes_the_given_end() {
    assert_eq!(guarded("test", 1, "panicked", || "done"), "done");
    assert_eq!(
        guarded("test", 1, "panicked", || panic!("boom")),
        "panicked"
    );
}
