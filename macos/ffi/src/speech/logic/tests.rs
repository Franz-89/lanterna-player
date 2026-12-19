use super::*;
use lanterna_core::speech::catalog;

#[test]
fn the_translation_server_binds_to_loopback_and_uses_the_graphics_card() {
    let line: Vec<_> = llama_args(Path::new("/m/g.gguf"), 8200, None)
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        line.join(" "),
        "-m /m/g.gguf --host 127.0.0.1 --port 8200 -ngl 99 -c 4096 -np 1 --no-webui"
    );
    let dir = tempfile::tempdir().unwrap();
    let engine = Some(&catalog::LLAMA_SERVER);
    let ids = |model| {
        missing_translation_components(dir.path(), engine, model)
            .iter()
            .map(|c| c.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(TranslationModel::Light),
        ["llama-server", "hy-mt3-1.8b-q4_k_m"]
    );
    assert_eq!(
        ids(TranslationModel::Accurate),
        ["llama-server", "hy-mt3-7b-q4_k_m"]
    );
    assert_eq!(
        missing_translation_components(dir.path(), None, TranslationModel::Light).len(),
        1
    );
}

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
fn the_log_has_no_wording_of_its_own_and_only_an_unreadable_answer_is_final() {
    use lanterna_core::speech::SpeechError as E;
    let text = describe_failure(&E::Status {
        code: 400,
        body: "invalid key sk-secret-123".into(),
    });
    assert_eq!(text, "status 400 (request refused)");
    assert_eq!(
        describe_failure(&E::Status {
            code: 401,
            body: String::new()
        }),
        "status 401 (key refused)"
    );
    assert_eq!(
        describe_failure(&E::Status {
            code: 429,
            body: String::new()
        }),
        "status 429 (no credit or too many requests)"
    );
    assert!(
        is_final(TranslateFail::Other)
            && is_final(TranslateFail::Server(401))
            && is_final(TranslateFail::Server(403))
            && is_final(TranslateFail::Server(404))
            && !is_final(TranslateFail::Server(500))
            && !is_final(TranslateFail::Network)
    );
}

#[test]
fn the_translation_server_gets_a_key_only_when_one_is_given() {
    let line: Vec<_> = llama_args(Path::new("/m/g.gguf"), 8200, Some("k3y"))
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(
        line.join(" ").ends_with("--no-webui --api-key k3y"),
        "{line:?}"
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
}
