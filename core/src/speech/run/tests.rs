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

#[test]
fn only_what_a_run_says_has_a_session() {
    let phase = SpeechEvent::Phase {
        session: 3,
        phase: Phase::Preparing,
    };
    assert_eq!(phase.session(), Some(3));
    let outcome = Outcome::Complete;
    let finished = SpeechEvent::Finished {
        session: 4,
        outcome,
    };
    assert_eq!(finished.session(), Some(4));
    let translating = |event| SpeechEvent::Translate(event).session();
    assert_eq!(
        translating(TranslateEvent::Calibrating { session: 5 }),
        Some(5)
    );
    let source = TranslateEvent::Source {
        session: 6,
        file: 1,
        source: Err(String::new()),
    };
    assert_eq!(translating(source), Some(6));
    assert_eq!(translating(TranslateEvent::ModelsChanged), None);
    assert_eq!(
        translating(TranslateEvent::LookupAbandoned { request: 7 }),
        None
    );
    assert_eq!(SpeechEvent::ModelsDeleted(true).session(), None);
    let cues = SpeechEvent::Cues {
        request: 8,
        srt: PathBuf::new(),
        cues: Vec::new(),
    };
    assert_eq!(cues.session(), None);
}
