use super::*;
use lanterna_core::speech::catalog;

#[test]
fn deleting_waits_for_work_but_not_for_a_run_that_only_waits() {
    use super::super::{Part, Phase, TPhase};
    assert!(!models_busy(None, None));
    assert!(
        models_busy(Some(Phase::Generating), None) && models_busy(Some(Phase::Preparing), None)
    );
    assert!(models_busy(Some(Phase::Downloading(Part::Model)), None));
    assert!(
        !models_busy(Some(Phase::Waiting), None),
        "a recognizer that waits for the playback is stopped for the deletion"
    );
    assert!(
        models_busy(None, Some(TPhase::Translating))
            && models_busy(None, Some(TPhase::Downloading))
    );
    assert!(!models_busy(None, Some(TPhase::Waiting)));
}

#[test]
fn the_log_names_what_linux_says_in_its_own_words() {
    use lanterna_core::speech::SpeechError as E;
    let text = describe_failure(&E::Status {
        code: 401,
        body: "invalid key sk-secret-123".into(),
    });
    assert_eq!(text, "status 401 (key refused)");
    assert_eq!(
        describe_failure(&E::Status {
            code: 403,
            body: String::new()
        }),
        "status 403 (forbidden)"
    );
    assert_eq!(
        describe_failure(&E::Status {
            code: 404,
            body: String::new()
        }),
        "status 404 (model or address not found)"
    );
    assert_eq!(
        describe_failure(&E::Status {
            code: 429,
            body: String::new()
        }),
        "status 429 (no credit or too many requests)"
    );
    assert_eq!(
        describe_failure(&E::Status {
            code: 400,
            body: "the prompt".into()
        }),
        "status 400 (request refused)"
    );
    assert!(
        is_final(TranslateFail::Other)
            && is_final(TranslateFail::Server(401))
            && is_final(TranslateFail::Server(403))
            && is_final(TranslateFail::Server(404))
            && !is_final(TranslateFail::Server(429))
            && !is_final(TranslateFail::Server(503))
            && !is_final(TranslateFail::Network)
    );
}

#[test]
fn the_components_of_a_run_come_with_the_engine_first() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Some(&catalog::WHISPER_RUNTIME);
    let ids = |engine| {
        missing_components(dir.path(), engine, WhisperModel::Small)
            .iter()
            .map(|c| c.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(engine), ["whisper-runtime", "whisper-small-q5_1"]);
    assert_eq!(ids(None), ["whisper-small-q5_1"]);
    let llama = Some(&catalog::LLAMA_SERVER);
    let missing = missing_translation_components(dir.path(), llama, TranslationModel::Light);
    assert_eq!(
        missing.iter().map(|c| c.id).collect::<Vec<_>>(),
        ["llama-server", "hy-mt3-1.8b-q4_k_m"]
    );
}
