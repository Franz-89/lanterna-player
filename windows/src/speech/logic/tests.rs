use super::*;

#[test]
fn a_drive_or_a_share_is_local_and_a_stream_is_not() {
    assert!(!is_local_file("https://example.com/a.mkv"));
    assert!(!is_local_file("rtsp://host/stream"));
    assert!(!is_local_file("file:///C:/a.mkv"));
    assert!(
        !is_local_file("a.mkv")
            && !is_local_file("")
            && !is_local_file("C:")
            && !is_local_file("C:a.mkv")
    );
    assert!(!is_local_file("\\\\server") && !is_local_file("\\\\?\\pipe\\x"));
    assert!(is_local_file("C:\\Films\\a.mkv") && is_local_file("d:/films/a.mkv"));
    assert!(is_local_file("\\\\nas\\share\\a.mkv"));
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
fn the_log_has_no_wording_of_its_own_for_statuses_and_failures_of_the_server_stop_the_translation()
{
    use lanterna_core::speech::SpeechError as E;
    assert_eq!(
        describe_failure(&E::Status {
            code: 401,
            body: "key".into()
        }),
        "status 401 (request refused)"
    );
    assert!(is_final(TranslateFail::Other));
    assert!(is_final(TranslateFail::Server(401)));
    assert!(is_final(TranslateFail::Server(403)));
    assert!(is_final(TranslateFail::Server(404)));
    assert!(
        !is_final(TranslateFail::Network)
            && !is_final(TranslateFail::Timeout)
            && !is_final(TranslateFail::Server(500))
    );
}

#[test]
fn the_engine_is_always_the_bundled_one_and_comes_first() {
    let dir = tempfile::tempdir().unwrap();
    let ids = |missing: Vec<&'static Component>| missing.iter().map(|c| c.id).collect::<Vec<_>>();
    assert_eq!(
        ids(missing_components(dir.path(), WhisperModel::Small)),
        ["whisper-runtime", "whisper-small-q5_1"]
    );
    assert_eq!(
        ids(missing_translation_components(
            dir.path(),
            TranslationModel::Light
        )),
        ["llama-server", "hy-mt3-1.8b-q4_k_m"]
    );
    assert_eq!(
        ids(missing_translation_components(
            dir.path(),
            TranslationModel::Accurate
        )),
        ["llama-server", "hy-mt3-7b-q4_k_m"]
    );
}

#[test]
fn a_first_open_looks_for_saved_subtitles_before_an_audio_track_is_selected() {
    use lanterna_core::media::tracks::{Track, TrackKind};
    let audio = |external| Track {
        id: 1,
        kind: TrackKind::Audio,
        title: None,
        lang: None,
        codec: None,
        default: false,
        forced: false,
        external,
        albumart: false,
        image: false,
    };
    assert!(cache_lookup_possible(&[audio(false)], true));
    assert!(!cache_lookup_possible(&[audio(true)], true));
    assert!(!cache_lookup_possible(&[audio(false)], false));
    assert!(!cache_lookup_possible(&[], true));
}
