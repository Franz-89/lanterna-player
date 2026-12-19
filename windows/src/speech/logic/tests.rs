use super::*;

fn track(id: i64, kind: TrackKind, external: bool) -> Track {
    Track { id, kind, title: None, lang: None, codec: None, default: false, forced: false, external, albumart: false }
}

#[test]
fn a_chunk_is_done_except_for_the_lines_that_could_not_be_translated() {
    assert_eq!(done_ranges((0.0, 30.0), &[]), [(0.0, 30.0)]);
    assert_eq!(done_ranges((0.0, 30.0), &[(10.0, 12.0)]), [(0.0, 10.0), (12.0, 30.0)]);
    assert_eq!(done_ranges((0.0, 30.0), &[(20.0, 22.0), (3.0, 4.0), (21.0, 24.0)]), [(0.0, 3.0), (4.0, 20.0), (24.0, 30.0)]);
    // A line that sticks out of the chunk, or fills it, leaves nothing or only the rest.
    assert_eq!(done_ranges((10.0, 20.0), &[(8.0, 12.0), (19.0, 25.0)]), [(12.0, 19.0)]);
    assert!(done_ranges((10.0, 12.0), &[(10.0, 12.0)]).is_empty());
}

#[test]
fn the_log_gets_the_status_and_a_fixed_reason_never_the_answer() {
    use lanterna_core::speech::SpeechError as E;
    assert_eq!(describe_failure(&E::Status { code: 307, body: String::new() }), "status 307 (redirect not followed)");
    let bad = describe_failure(&E::Status { code: 400, body: "the prompt was: hello".into() });
    assert_eq!(bad, "status 400 (request refused)");
    assert!(!bad.contains("prompt"));
    assert_eq!(describe_failure(&E::Status { code: 500, body: "secret".into() }), "status 500 (server error)");
    assert_eq!(describe_failure(&E::Timeout), "timed out");
    // The error itself no longer carries the body either.
    assert!(!E::Status { code: 500, body: "secret".into() }.to_string().contains("secret"));
}

#[test]
fn auto_picks_the_turbo_for_a_discrete_card_until_a_speed_is_known() {
    assert_eq!(pick_model(ModelChoice::Auto, Gpu::Discrete, None), WhisperModel::Turbo);
    assert_eq!(pick_model(ModelChoice::Auto, Gpu::Integrated, None), WhisperModel::Small);
    assert_eq!(pick_model(ModelChoice::Auto, Gpu::None, None), WhisperModel::Small);
    // A measurement overrides the guess in both directions.
    assert_eq!(pick_model(ModelChoice::Auto, Gpu::Discrete, Some(1.2)), WhisperModel::Small);
    assert_eq!(pick_model(ModelChoice::Auto, Gpu::Integrated, Some(5.0)), WhisperModel::Turbo);
    // The explicit choices ignore the hardware.
    assert_eq!(pick_model(ModelChoice::Accurate, Gpu::None, None), WhisperModel::Turbo);
    assert_eq!(pick_model(ModelChoice::Fast, Gpu::Discrete, Some(20.0)), WhisperModel::Small);
}

#[test]
fn everything_is_missing_in_an_empty_folder_and_the_engine_comes_first() {
    let dir = tempfile::tempdir().unwrap();
    let missing = missing_components(dir.path(), WhisperModel::Small);
    assert_eq!(missing.iter().map(|c| c.id).collect::<Vec<_>>(), ["whisper-runtime", "whisper-small-q5_1"]);
    assert_eq!(total_bytes(&missing), 19_503_782 + 190_085_487);
    // The engine is installed once its marker file is there; a model once it has the pinned size.
    let runtime = &catalog::WHISPER_RUNTIME;
    std::fs::create_dir_all(runtime.install_dir(dir.path())).unwrap();
    std::fs::write(runtime.main_file(dir.path()), b"x").unwrap();
    assert_eq!(missing_components(dir.path(), WhisperModel::Small).len(), 1);
    let model = WhisperModel::Small.component();
    std::fs::create_dir_all(model.install_dir(dir.path())).unwrap();
    std::fs::write(model.main_file(dir.path()), b"too short").unwrap();
    assert_eq!(missing_components(dir.path(), WhisperModel::Small).len(), 1, "a partial model is still missing");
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
    assert_eq!(coverage_percent(&[(590.0, 700.0)], 600.0), 1, "the part beyond the end does not count");
    assert_eq!(coverage_percent(&[(0.0, 10.0)], 0.0), 0);
    assert_eq!(coverage_percent(&[(0.0, 10.0)], f64::NAN), 0);
    assert_eq!(coverage_percent(&[(0.0, 299.9)], 600.0), 49, "rounded down: 100 means done");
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
    assert_eq!(audio_stream_index(&tracks, Some(3)), None, "an external audio file is not in the media file");
    assert_eq!(audio_stream_index(&tracks, Some(9)), None);
    assert_eq!(audio_stream_index(&tracks, None), None);
    // mpv ids need not start at 1 or be contiguous.
    let odd = vec![track(5, TrackKind::Audio, false), track(9, TrackKind::Audio, false)];
    assert_eq!(audio_stream_index(&odd, Some(9)), Some(1));
    assert!(has_audio(&tracks) && !has_audio(&[track(3, TrackKind::Audio, true), track(1, TrackKind::Video, false)]));
}

#[test]
fn a_drive_or_a_share_is_local_and_a_stream_is_not() {
    assert!(!is_local_file("https://example.com/a.mkv"));
    assert!(!is_local_file("rtsp://host/stream"));
    assert!(!is_local_file("file:///C:/a.mkv"));
    assert!(!is_local_file("a.mkv") && !is_local_file("") && !is_local_file("C:") && !is_local_file("C:a.mkv"));
    assert!(!is_local_file("\\\\server") && !is_local_file("\\\\?\\pipe\\x"));
    assert!(is_local_file("C:\\Films\\a.mkv") && is_local_file("d:/films/a.mkv"));
    assert!(is_local_file("\\\\nas\\share\\a.mkv"));
}

#[test]
fn generated_subtitles_of_the_audio_left_follow_the_new_audio() {
    // Italian audio with its own generated subtitles shown: they move to the new audio.
    assert!(follows_audio(true, Some(0), Some("it"), 0, Some("ita")));
    assert!(follows_audio(true, Some(0), None, 0, None), "the same stream needs no language");
    // Another stream in the same language (a commentary in Italian, say).
    assert!(follows_audio(true, Some(2), Some("it"), 0, Some("ita")));
    // Italian audio with English generated subtitles: switching to German keeps them English.
    assert!(!follows_audio(true, Some(1), Some("en"), 0, Some("ita")));
    assert!(!follows_audio(true, Some(1), None, 0, Some("ita")), "an unknown language does not follow");
    // Other subtitles shown (a translation, a track of the file, none): the generation goes on.
    assert!(!follows_audio(false, Some(0), Some("it"), 0, Some("ita")));
    assert!(!follows_audio(true, None, None, 0, None));
}

#[test]
fn the_cache_tag_tells_a_forced_language_from_detection() {
    assert_eq!(spoken_tag(None), "auto");
    assert_eq!(spoken_tag(Some("")), "auto");
    assert_eq!(spoken_tag(Some("IT")), "src-it");
}

#[test]
fn server_arguments_bind_to_loopback_and_force_the_processor_on_request() {
    let args = server_args(Path::new("C:/m/ggml.bin"), 8123, 6, false);
    let line: Vec<_> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(line.join(" "), "-m C:/m/ggml.bin --host 127.0.0.1 --port 8123 -t 6");
    let cpu = server_args(Path::new("m"), 1, 2, true);
    assert_eq!(cpu.last().unwrap(), "-ng");
    assert_eq!((thread_count(1), thread_count(12), thread_count(64)), (2, 6, 8));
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
    let status = |code| E::Status { code, body: String::new() };
    assert_eq!(translate_failure(&status(400)), TranslateFail::Server(400));
    assert_eq!(translate_failure(&status(502)), TranslateFail::Server(502));
    assert_eq!(translate_failure(&E::Timeout), TranslateFail::Timeout);
    assert_eq!(translate_failure(&E::Http("x".into())), TranslateFail::Network);
    assert_eq!(translate_failure(&E::Io("x".into())), TranslateFail::Network);
    assert_eq!(translate_failure(&E::Parse("x".into())), TranslateFail::Other);
    assert_eq!(translate_failure(&E::Unsupported("x".into())), TranslateFail::Other);
    assert!(is_final(TranslateFail::Other));
    assert!(is_final(TranslateFail::Server(401)));
    assert!(is_final(TranslateFail::Server(403)));
    assert!(is_final(TranslateFail::Server(404)));
    assert!(!is_final(TranslateFail::Network) && !is_final(TranslateFail::Timeout) && !is_final(TranslateFail::Server(500)));
}

#[test]
fn the_target_is_the_preferred_subtitle_language_or_the_interface_language() {
    let langs = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(translation_target(&langs(&["it", "en"]), "en"), "it");
    assert_eq!(translation_target(&langs(&[]), "de"), "de");
    assert_eq!(translation_target(&langs(&["", "xx"]), "fr"), "fr", "an unknown language falls back");
}

fn sub(codec: &str, lang: Option<&str>) -> Track {
    Track { id: 1, kind: TrackKind::Subtitle, title: None, lang: lang.map(Into::into), codec: Some(codec.into()), default: false, forced: false, external: false, albumart: false }
}

#[test]
fn translating_is_offered_for_text_in_another_language() {
    assert_eq!(translate_avail(None, None, "it"), TranslateAvail::NoSubtitle);
    assert_eq!(translate_avail(Some(&sub("hdmv_pgs_subtitle", Some("eng"))), Some("eng"), "it"), TranslateAvail::Pictures);
    assert_eq!(translate_avail(Some(&sub("subrip", Some("ita"))), Some("ita"), "it"), TranslateAvail::SameLanguage);
    assert_eq!(translate_avail(Some(&sub("subrip", Some("eng"))), Some("eng"), "it"), TranslateAvail::Ready);
    assert_eq!(translate_avail(Some(&sub("ass", None)), None, "it"), TranslateAvail::Ready, "an unknown language is tried");
    assert!(is_image_codec(Some("dvd_subtitle")) && !is_image_codec(Some("ass")) && !is_image_codec(None));
}

#[test]
fn gaps_are_what_is_not_covered() {
    assert_eq!(gaps(&[], 100.0), [(0.0, 100.0)]);
    assert_eq!(gaps(&[(0.0, 30.0), (60.0, 90.0)], 100.0), [(30.0, 60.0), (90.0, 100.0)]);
    assert!(gaps(&[(0.0, 100.0)], 100.0).is_empty());
}

#[test]
fn deleting_waits_for_work_but_not_for_a_run_that_only_waits() {
    use super::super::{Part, Phase, TPhase};
    assert!(!models_busy(None, None));
    assert!(models_busy(Some(Phase::Generating), None) && models_busy(Some(Phase::Preparing), None));
    assert!(models_busy(Some(Phase::Downloading(Part::Model)), None));
    assert!(!models_busy(Some(Phase::Waiting), None), "a recognizer that waits for the playback is stopped for the deletion");
    assert!(models_busy(None, Some(TPhase::Translating)) && models_busy(None, Some(TPhase::Downloading)));
    assert!(!models_busy(None, Some(TPhase::Waiting)));
}

#[test]
fn the_translation_server_binds_to_loopback_and_uses_the_graphics_card() {
    let line: Vec<_> = llama_args(Path::new("C:/m/g.gguf"), 8200, Placement::Gpu, 6).iter().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(line.join(" "), "-m C:/m/g.gguf --host 127.0.0.1 --port 8200 -ngl 99 -c 4096 --no-webui");
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        missing_translation_components(dir.path(), TranslationModel::Light).iter().map(|c| c.id).collect::<Vec<_>>(),
        ["llama-server", "hy-mt3-1.8b-q4_k_m"]
    );
    assert_eq!(
        missing_translation_components(dir.path(), TranslationModel::Accurate).iter().map(|c| c.id).collect::<Vec<_>>(),
        ["llama-server", "hy-mt3-7b-q4_k_m"]
    );
}

#[test]
fn llama_args_for_the_gpu_keep_ngl_99() {
    let args = llama_args(Path::new("C:/m/hy-mt3.gguf"), 8200, Placement::Gpu, 6);
    let line: Vec<_> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(line.join(" "), "-m C:/m/hy-mt3.gguf --host 127.0.0.1 --port 8200 -ngl 99 -c 4096 --no-webui");
    assert!(!line.iter().any(|a| a == "--device" || a == "-t"));
}

#[test]
fn llama_args_for_the_processor_have_ngl_0_device_none_and_threads() {
    let args = llama_args(Path::new("C:/m/hy-mt3.gguf"), 8201, Placement::Cpu, thread_count(12));
    let line: Vec<_> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(
        line.join(" "),
        "-m C:/m/hy-mt3.gguf --host 127.0.0.1 --port 8201 -ngl 0 --device none -t 6 -c 4096 --no-webui"
    );
}

#[test]
fn server_env_pins_the_chosen_index() {
    let discrete = GpuInfo { kind: Gpu::Discrete, name: "AMD Radeon RX 6700 XT".into(), vram: 12 * super::super::gpu::GIB, index: 2 };
    assert_eq!(
        server_env(&discrete, Placement::Gpu),
        vec![(OsString::from("GGML_VK_VISIBLE_DEVICES"), Some(OsString::from("2")))]
    );
    let integrated = GpuInfo { kind: Gpu::Integrated, name: "Intel Iris Xe".into(), vram: 4 * super::super::gpu::GIB, index: 0 };
    assert_eq!(
        server_env(&integrated, Placement::Gpu),
        vec![(OsString::from("GGML_VK_VISIBLE_DEVICES"), Some(OsString::from("0")))]
    );
}

#[test]
fn server_env_removes_the_variable_on_the_processor_path() {
    let discrete = GpuInfo { kind: Gpu::Discrete, name: "RTX".into(), vram: 8 * super::super::gpu::GIB, index: 1 };
    assert_eq!(
        server_env(&discrete, Placement::Cpu),
        vec![(OsString::from("GGML_VK_VISIBLE_DEVICES"), None)]
    );
    let none = GpuInfo { kind: Gpu::None, name: String::new(), vram: 0, index: 0 };
    assert_eq!(
        server_env(&none, Placement::Cpu),
        vec![(OsString::from("GGML_VK_VISIBLE_DEVICES"), None)]
    );
    assert_eq!(
        server_env(&none, Placement::Gpu),
        vec![(OsString::from("GGML_VK_VISIBLE_DEVICES"), None)]
    );
}

#[test]
fn whisper_args_are_unchanged_for_the_gpu() {
    let args = server_args(Path::new("C:/m/ggml-turbo.bin"), 8123, 6, false);
    let line: Vec<_> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(line.join(" "), "-m C:/m/ggml-turbo.bin --host 127.0.0.1 --port 8123 -t 6");
    assert!(!line.iter().any(|a| a == "-ng"));
}

#[test]
fn hybrid_laptop_pins_the_discrete_index_and_the_cpu_path_hides_every_gpu() {
    // Integrated GPU at Vulkan index 0, discrete GPU chosen at index 1.
    let gpu = GpuInfo { kind: Gpu::Discrete, name: "NVIDIA RTX 4060".into(), vram: 8 * super::super::gpu::GIB, index: 1 };

    // GPU path pins the discrete card's Vulkan index.
    assert_eq!(
        server_env(&gpu, Placement::Gpu),
        vec![(OsString::from("GGML_VK_VISIBLE_DEVICES"), Some(OsString::from("1")))]
    );
    let gpu_llama: Vec<_> = llama_args(Path::new("m.gguf"), 8200, Placement::Gpu, 6)
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(gpu_llama.windows(2).any(|w| w == ["-ngl", "99"]));
    assert!(!gpu_llama.iter().any(|a| a == "--device"));

    // CPU path clears the env override and explicitly disables GPU offloading so the iGPU is never picked up.
    assert_eq!(
        server_env(&gpu, Placement::Cpu),
        vec![(OsString::from("GGML_VK_VISIBLE_DEVICES"), None)]
    );
    let cpu_llama: Vec<_> = llama_args(Path::new("m.gguf"), 8200, Placement::Cpu, 6)
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(cpu_llama.windows(2).any(|w| w == ["-ngl", "0"]));
    assert!(cpu_llama.windows(2).any(|w| w == ["--device", "none"]));
    assert!(cpu_llama.windows(2).any(|w| w == ["-t", "6"]));
    let cpu_whisper = server_args(Path::new("w.bin"), 8123, 6, true);
    assert!(cpu_whisper.iter().any(|a| a == "-ng"));
}
