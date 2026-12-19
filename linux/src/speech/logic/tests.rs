use super::*;

fn track(id: i64, kind: TrackKind, external: bool) -> Track {
    Track {
        id,
        kind,
        title: None,
        lang: None,
        codec: None,
        default: false,
        forced: false,
        external,
        albumart: false,
    }
}

#[test]
fn a_quick_second_switch_follows_the_stream_the_run_moved_to() {
    // Italian (0) shown, the run moved to 1 and has shown nothing yet: leaving 1 follows.
    let (stream, language) = generated_source(Some(1), Some(0), Some("it"));
    assert_eq!((stream, language.as_deref()), (Some(1), None));
    assert!(follows_audio(
        true,
        stream,
        language.as_deref(),
        1,
        Some("deu")
    ));
    // Once the run's own text shows, the entry shown is the source again.
    let (stream, language) = generated_source(Some(1), Some(1), Some("en"));
    assert_eq!((stream, language.as_deref()), (Some(1), Some("en")));
    assert_eq!(
        generated_source(None, Some(0), Some("it")),
        (Some(0), Some("it".to_string()))
    );
}

#[test]
fn a_cached_entry_shows_while_nothing_else_shows_that_audio() {
    assert!(shows_cached(None, Some(0), 1), "nothing generates");
    assert!(
        shows_cached(Some(1), Some(0), 1),
        "the run moved to this audio and has shown nothing yet"
    );
    assert!(
        !shows_cached(Some(1), Some(1), 1),
        "the run shows its own text"
    );
    assert!(!shows_cached(Some(2), Some(0), 1), "a run on another audio");
}

#[test]
fn generated_subtitles_of_the_audio_left_follow_the_new_audio() {
    // Italian audio with its own generated subtitles shown: they move to the new audio.
    assert!(follows_audio(true, Some(0), Some("it"), 0, Some("ita")));
    assert!(
        follows_audio(true, Some(0), None, 0, None),
        "the same stream needs no language"
    );
    // Another stream in the same language (a commentary in Italian, say).
    assert!(follows_audio(true, Some(2), Some("it"), 0, Some("ita")));
    // Italian audio with English generated subtitles: switching to German keeps them English.
    assert!(!follows_audio(true, Some(1), Some("en"), 0, Some("ita")));
    assert!(
        !follows_audio(true, Some(1), None, 0, Some("ita")),
        "an unknown language does not follow"
    );
    // Other subtitles shown (a translation, a track of the file, none): the generation goes on.
    assert!(!follows_audio(false, Some(0), Some("it"), 0, Some("ita")));
    assert!(!follows_audio(true, None, None, 0, None));
}

#[test]
fn a_chunk_is_done_except_for_the_lines_that_could_not_be_translated() {
    assert_eq!(done_ranges((0.0, 30.0), &[]), [(0.0, 30.0)]);
    assert_eq!(
        done_ranges((0.0, 30.0), &[(10.0, 12.0)]),
        [(0.0, 10.0), (12.0, 30.0)]
    );
    assert_eq!(
        done_ranges((0.0, 30.0), &[(20.0, 22.0), (3.0, 4.0), (21.0, 24.0)]),
        [(0.0, 3.0), (4.0, 20.0), (24.0, 30.0)]
    );
    // A line that sticks out of the chunk, or fills it, leaves nothing or only the rest.
    assert_eq!(
        done_ranges((10.0, 20.0), &[(8.0, 12.0), (19.0, 25.0)]),
        [(12.0, 19.0)]
    );
    assert!(done_ranges((10.0, 12.0), &[(10.0, 12.0)]).is_empty());
}

#[test]
fn the_log_gets_the_status_and_a_fixed_reason_never_the_answer() {
    use lanterna_core::speech::SpeechError as E;
    let text = describe_failure(&E::Status {
        code: 401,
        body: "invalid key sk-secret-123".into(),
    });
    assert_eq!(text, "status 401 (key refused)");
    assert!(
        !describe_failure(&E::Status {
            code: 400,
            body: "the prompt was: hello".into()
        })
        .contains("prompt")
    );
    assert_eq!(
        describe_failure(&E::Status {
            code: 307,
            body: String::new()
        }),
        "status 307 (redirect not followed)"
    );
    assert_eq!(describe_failure(&E::Timeout), "timed out");
    // The error itself no longer carries the body either.
    assert!(
        !E::Status {
            code: 500,
            body: "secret".into()
        }
        .to_string()
        .contains("secret")
    );
}

#[test]
fn auto_picks_the_turbo_for_a_discrete_card_until_a_speed_is_known() {
    assert_eq!(
        pick_model(ModelChoice::Auto, Gpu::Discrete, None),
        WhisperModel::Turbo
    );
    assert_eq!(
        pick_model(ModelChoice::Auto, Gpu::Integrated, None),
        WhisperModel::Small
    );
    assert_eq!(
        pick_model(ModelChoice::Auto, Gpu::None, None),
        WhisperModel::Small
    );
    // A measurement overrides the guess in both directions.
    assert_eq!(
        pick_model(ModelChoice::Auto, Gpu::Discrete, Some(1.2)),
        WhisperModel::Small
    );
    assert_eq!(
        pick_model(ModelChoice::Auto, Gpu::Integrated, Some(5.0)),
        WhisperModel::Turbo
    );
    // The explicit choices ignore the hardware.
    assert_eq!(
        pick_model(ModelChoice::Accurate, Gpu::None, None),
        WhisperModel::Turbo
    );
    assert_eq!(
        pick_model(ModelChoice::Fast, Gpu::Discrete, Some(20.0)),
        WhisperModel::Small
    );
}

#[test]
fn everything_is_missing_in_an_empty_folder_and_the_engine_comes_first() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Some(&catalog::WHISPER_RUNTIME);
    let missing = missing_components(dir.path(), engine, WhisperModel::Small);
    assert_eq!(
        missing.iter().map(|c| c.id).collect::<Vec<_>>(),
        ["whisper-runtime", "whisper-small-q5_1"]
    );
    assert_eq!(total_bytes(&missing), 19_503_782 + 190_085_487);
    assert_eq!(
        missing_components(dir.path(), None, WhisperModel::Small).len(),
        1,
        "an engine found on the system is not asked for"
    );
    // The engine is installed once its marker file is there; a model once it has the pinned size.
    let runtime = &catalog::WHISPER_RUNTIME;
    std::fs::create_dir_all(runtime.install_dir(dir.path())).unwrap();
    std::fs::write(runtime.main_file(dir.path()), b"x").unwrap();
    assert_eq!(
        missing_components(dir.path(), engine, WhisperModel::Small).len(),
        1
    );
    let model = WhisperModel::Small.component();
    std::fs::create_dir_all(model.install_dir(dir.path())).unwrap();
    std::fs::write(model.main_file(dir.path()), b"too short").unwrap();
    assert_eq!(
        missing_components(dir.path(), engine, WhisperModel::Small).len(),
        1,
        "a partial model is still missing"
    );
}

#[test]
fn megabytes_round_and_never_show_zero_for_a_real_file() {
    assert_eq!(megabytes(0), 0);
    assert_eq!(megabytes(1), 1);
    assert_eq!(megabytes(19_503_782), 20);
    assert_eq!(megabytes(574_041_195), 574);
    assert_eq!(megabytes(2_499_999), 2);
}

#[test]
fn download_percent_covers_all_files_and_never_passes_100() {
    assert_eq!(download_percent(0, 0, 200), 0);
    assert_eq!(download_percent(0, 50, 200), 25);
    assert_eq!(download_percent(100, 50, 200), 75);
    assert_eq!(download_percent(100, 500, 200), 100);
    assert_eq!(download_percent(0, 10, 0), 0);
}

#[test]
fn coverage_percent_counts_the_covered_seconds() {
    assert_eq!(coverage_percent(&[], 600.0), 0);
    assert_eq!(coverage_percent(&[(0.0, 30.0), (100.0, 160.0)], 600.0), 15);
    assert_eq!(coverage_percent(&[(0.0, 600.0)], 600.0), 100);
    assert_eq!(
        coverage_percent(&[(590.0, 700.0)], 600.0),
        1,
        "the part beyond the end does not count"
    );
    assert_eq!(coverage_percent(&[(0.0, 10.0)], 0.0), 0);
    assert_eq!(coverage_percent(&[(0.0, 10.0)], f64::NAN), 0);
    assert_eq!(
        coverage_percent(&[(0.0, 299.9)], 600.0),
        49,
        "rounded down: 100 means done"
    );
}

#[test]
fn the_audio_index_counts_the_files_own_audio_streams() {
    let tracks = vec![
        track(1, TrackKind::Video, false),
        track(1, TrackKind::Audio, false),
        track(2, TrackKind::Audio, false),
        track(3, TrackKind::Audio, true),
        track(1, TrackKind::Subtitle, false),
    ];
    assert_eq!(audio_stream_index(&tracks, Some(1)), Some(0));
    assert_eq!(audio_stream_index(&tracks, Some(2)), Some(1));
    assert_eq!(
        audio_stream_index(&tracks, Some(3)),
        None,
        "an external audio file is not in the media file"
    );
    assert_eq!(audio_stream_index(&tracks, Some(9)), None);
    assert_eq!(audio_stream_index(&tracks, None), None);
    // mpv ids need not start at 1 or be contiguous.
    let odd = vec![
        track(5, TrackKind::Audio, false),
        track(9, TrackKind::Audio, false),
    ];
    assert_eq!(audio_stream_index(&odd, Some(9)), Some(1));
    assert!(
        has_audio(&tracks)
            && !has_audio(&[
                track(3, TrackKind::Audio, true),
                track(1, TrackKind::Video, false)
            ])
    );
}

#[test]
fn an_absolute_path_is_local_and_a_stream_is_not() {
    assert!(!is_local_file("https://example.com/a.mkv"));
    assert!(!is_local_file("rtsp://host/stream"));
    assert!(!is_local_file("file:///home/a.mkv"));
    assert!(!is_local_file("a.mkv") && !is_local_file("") && !is_local_file("dvd://1"));
    assert!(is_local_file("/home/me/Films/a.mkv") && is_local_file("/mnt/nas/a b.mkv"));
}

#[test]
fn the_cache_tag_tells_a_forced_language_from_detection() {
    assert_eq!(spoken_tag(None), "auto");
    assert_eq!(spoken_tag(Some("")), "auto");
    assert_eq!(spoken_tag(Some("IT")), "src-it");
}

#[test]
fn server_arguments_bind_to_loopback_and_force_the_processor_on_request() {
    let args = server_args(Path::new("/m/ggml.bin"), 8123, 6, false);
    let line: Vec<_> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        line.join(" "),
        "-m /m/ggml.bin --host 127.0.0.1 --port 8123 -t 6"
    );
    let cpu = server_args(Path::new("m"), 1, 2, true);
    assert_eq!(cpu.last().unwrap(), "-ng");
    assert_eq!(
        (thread_count(1), thread_count(12), thread_count(64)),
        (2, 6, 8)
    );
}

#[test]
fn the_realtime_factor_ignores_short_chunks() {
    assert_eq!(realtime_factor(30.0, 3.0), Some(10.0));
    assert_eq!(realtime_factor(5.0, 1.0), None);
    assert_eq!(realtime_factor(30.0, 0.0), None);
}

#[test]
fn failures_are_named_by_what_the_user_can_do() {
    use lanterna_core::speech::SpeechError as E;
    let status = |code| E::Status {
        code,
        body: String::new(),
    };
    assert_eq!(translate_failure(&status(502)), TranslateFail::Server(502));
    assert_eq!(translate_failure(&E::Timeout), TranslateFail::Timeout);
    assert_eq!(
        translate_failure(&E::Http("x".into())),
        TranslateFail::Network
    );
    assert_eq!(
        translate_failure(&E::Unsupported("x".into())),
        TranslateFail::Other
    );
    assert!(is_final(TranslateFail::Other) && !is_final(TranslateFail::Network));
}

#[test]
fn the_target_is_the_preferred_subtitle_language_or_the_interface_language() {
    let langs = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(translation_target(&langs(&["it", "en"]), "en"), "it");
    assert_eq!(translation_target(&langs(&[]), "de"), "de");
    assert_eq!(
        translation_target(&langs(&["", "xx"]), "fr"),
        "fr",
        "an unknown language falls back"
    );
}

fn sub(codec: &str, lang: Option<&str>) -> Track {
    Track {
        id: 1,
        kind: TrackKind::Subtitle,
        title: None,
        lang: lang.map(Into::into),
        codec: Some(codec.into()),
        default: false,
        forced: false,
        external: false,
        albumart: false,
    }
}

#[test]
fn translating_is_offered_for_text_in_another_language() {
    assert_eq!(
        translate_avail(None, None, "it"),
        TranslateAvail::NoSubtitle
    );
    assert_eq!(
        translate_avail(
            Some(&sub("hdmv_pgs_subtitle", Some("eng"))),
            Some("eng"),
            "it"
        ),
        TranslateAvail::Pictures
    );
    assert_eq!(
        translate_avail(Some(&sub("subrip", Some("ita"))), Some("ita"), "it"),
        TranslateAvail::SameLanguage
    );
    assert_eq!(
        translate_avail(Some(&sub("subrip", Some("eng"))), Some("eng"), "it"),
        TranslateAvail::Ready
    );
    assert_eq!(
        translate_avail(Some(&sub("ass", None)), None, "it"),
        TranslateAvail::Ready,
        "an unknown language is tried"
    );
    assert!(
        is_image_codec(Some("dvd_subtitle"))
            && !is_image_codec(Some("ass"))
            && !is_image_codec(None)
    );
}

#[test]
fn gaps_are_what_is_not_covered() {
    assert_eq!(gaps(&[], 100.0), [(0.0, 100.0)]);
    assert_eq!(
        gaps(&[(0.0, 30.0), (60.0, 90.0)], 100.0),
        [(30.0, 60.0), (90.0, 100.0)]
    );
    assert!(gaps(&[(0.0, 100.0)], 100.0).is_empty());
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

fn args(placement: Placement, threads: u32) -> String {
    llama_args(Path::new("/m/hy-mt3.gguf"), 8200, placement, threads)
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn llama_args_for_the_graphics_card_offload_every_layer() {
    assert_eq!(
        args(Placement::Gpu, 6),
        "-m /m/hy-mt3.gguf --host 127.0.0.1 --port 8200 -ngl 99 -c 4096 --no-webui"
    );
}

#[test]
fn llama_args_for_the_processor_offload_nothing_and_set_the_threads() {
    assert_eq!(
        args(Placement::Cpu, thread_count(12)),
        "-m /m/hy-mt3.gguf --host 127.0.0.1 --port 8200 -ngl 0 --device none -t 6 -c 4096 --no-webui"
    );
}

fn card(kind: Gpu, index: u32) -> GpuInfo {
    GpuInfo {
        kind,
        name: "card".into(),
        vram: 8 * super::super::gpu::GIB,
        index,
    }
}

#[test]
fn the_servers_are_pinned_to_the_chosen_card_and_the_processor_path_hides_every_card() {
    let pin = |index: &str| {
        vec![(
            OsString::from("GGML_VK_VISIBLE_DEVICES"),
            Some(OsString::from(index)),
        )]
    };
    let unset = vec![(OsString::from("GGML_VK_VISIBLE_DEVICES"), None)];
    // A hybrid laptop: the integrated card is index 0, the chosen discrete one index 1.
    assert_eq!(
        server_env(&card(Gpu::Discrete, 1), Placement::Gpu),
        pin("1")
    );
    assert_eq!(
        server_env(&card(Gpu::Integrated, 0), Placement::Gpu),
        pin("0")
    );
    assert_eq!(server_env(&card(Gpu::Discrete, 1), Placement::Cpu), unset);
    assert_eq!(server_env(&card(Gpu::None, 0), Placement::Gpu), unset);
    assert_eq!(server_env(&card(Gpu::None, 0), Placement::Cpu), unset);
}

#[test]
fn the_translation_components_follow_the_model() {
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
    assert_eq!(ids(TranslationModel::Accurate).len(), 2);
    assert_ne!(
        ids(TranslationModel::Accurate)[1],
        ids(TranslationModel::Light)[1]
    );
}

#[test]
fn legacy_files_are_listed_measured_and_removed_only_when_verified() {
    let dir = tempfile::tempdir().unwrap();
    assert!(legacy_translation_files(dir.path()).is_empty());
    let old = dir.path().join("translation");
    std::fs::create_dir_all(&old).unwrap();
    let file = old.join(catalog::LEGACY_TRANSLATION_FILES[0]);
    std::fs::write(&file, vec![0u8; 1234]).unwrap();
    assert_eq!(legacy_translation_files(dir.path()), vec![file.clone()]);
    assert_eq!(legacy_translation_bytes(dir.path()), 1234);
    assert_eq!(cleanup_legacy(dir.path(), false), 0);
    assert!(
        file.is_file(),
        "an unverified replacement keeps the old model"
    );
    assert_eq!(cleanup_legacy(dir.path(), true), 1234);
    assert!(!file.exists());
    assert_eq!(cleanup_legacy(dir.path(), true), 0);
}
