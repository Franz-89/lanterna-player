use super::super::Dirs;
use super::super::TFail;
use super::super::TranslateEvent;
use super::super::gpu;
use super::super::logic;
use super::super::models;
use super::backend::Backend;
use super::backend::cleanup_legacy_if_verified;
use super::backend::delete_model_after_stopping_server;
use super::run::finish_setup;
use super::run::finish_with_calibration;
use super::run::run;
use super::session::translate;
use super::text::unavailable_outcome;
use super::*;
use crate::speech::gpu::Hardware;
use crate::speech::models::CpuState;
use crate::speech::models::Placement;
use crate::speech::models::Plan;
use crate::speech::models::Why;
use crate::speech::procs::Server;
use crate::speech::procs::ServerSlot;
use crate::strings;
use crate::strings::Lang;
use crate::video::engine::CoreEvent;
use crate::video::engine::Events;
use lanterna_core::speech::Cue;
use lanterna_core::speech::SubtitleCache;
use lanterna_core::speech::cache_key_for_file;
use lanterna_core::speech::catalog;
use lanterna_core::speech::catalog::Component;
use lanterna_core::speech::catalog::CpuCheck;
use lanterna_core::speech::catalog::TranslationChoice;
use lanterna_core::speech::catalog::TranslationModel;
use lanterna_core::speech::coord::Feed;
use lanterna_core::speech::source::TrackSource;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

#[test]
fn the_confirmation_names_the_old_model_only_when_it_exists() {
    strings::set_language(Lang::En);
    let dir = tempfile::tempdir().unwrap();
    let light = confirm_text(
        &[&catalog::LLAMA_SERVER, &catalog::HY_MT3_LIGHT],
        dir.path(),
    );
    assert!(
        light.contains("31 MB") && light.contains("1348 MB") && light.contains("1379 MB"),
        "{light}"
    );
    assert!(
        light.contains("Hy-MT3 1.8B") && light.contains(&dir.path().to_string_lossy().into_owned()),
        "{light}"
    );
    assert!(
        !light.contains("Gemma")
            && !light.contains("Google")
            && !light.contains("old translation model"),
        "{light}"
    );

    let accurate = confirm_text(&[&catalog::HY_MT3_ACCURATE], dir.path());
    assert!(
        accurate.contains("Hy-MT3 7B") && accurate.contains("5146 MB"),
        "{accurate}"
    );
    assert!(!accurate.contains("old translation model"), "{accurate}");

    // Place a legacy Gemma model in `translation/`: the confirmation now notes it will be deleted.
    let tr_dir = dir.path().join("translation");
    std::fs::create_dir_all(&tr_dir).unwrap();
    let legacy = tr_dir.join(catalog::LEGACY_TRANSLATION_FILES[0]);
    std::fs::write(&legacy, vec![0u8; 2_500_000]).unwrap();
    let with_old = confirm_text(&[&catalog::HY_MT3_LIGHT], dir.path());
    assert!(
        with_old.contains("old translation model") && with_old.contains("3 MB"),
        "{with_old}"
    );
}

fn gpu_hardware() -> Arc<Hardware> {
    Arc::new(Hardware {
        gpu: crate::speech::gpu::GpuInfo {
            kind: logic::Gpu::Discrete,
            name: "Test GPU".into(),
            vram: 12 * crate::speech::gpu::GIB,
            index: 0,
        },
        cpu: crate::speech::gpu::CpuInfo {
            name: "Test CPU".into(),
            logical: 8,
            avx2: true,
            ram_total: 16 * crate::speech::gpu::GIB,
        },
    })
}

fn unfit_hardware() -> Arc<Hardware> {
    Arc::new(Hardware {
        gpu: crate::speech::gpu::GpuInfo {
            kind: logic::Gpu::None,
            name: String::new(),
            vram: 0,
            index: 0,
        },
        cpu: crate::speech::gpu::CpuInfo {
            name: "Old CPU".into(),
            logical: 2,
            avx2: false,
            ram_total: 2 * crate::speech::gpu::GIB,
        },
    })
}

fn cpu_hardware() -> Arc<Hardware> {
    Arc::new(Hardware {
        gpu: crate::speech::gpu::GpuInfo {
            kind: logic::Gpu::None,
            name: String::new(),
            vram: 0,
            index: 0,
        },
        cpu: crate::speech::gpu::CpuInfo {
            name: "AMD Ryzen 5 3600".into(),
            logical: 12,
            avx2: true,
            ram_total: 16 * crate::speech::gpu::GIB,
        },
    })
}

fn default_plan() -> Plan {
    Plan {
        model: TranslationModel::Light,
        placement: Placement::Gpu,
    }
}

fn config(dir: &std::path::Path, events: &Arc<Events>, source: Source, duration: f64) -> Config {
    let media = dir.join("film.mkv");
    std::fs::write(&media, b"x").unwrap();
    Config {
        session: 1,
        owner: 0,
        silent: false,
        setup_only: false,
        choice: TranslationChoice::Auto,
        hardware: gpu_hardware(),
        cpu_check: None,
        force_calibration: false,
        events: Arc::clone(events),
        media,
        duration,
        ffmpeg: "no-ffmpeg".into(),
        dirs: Dirs {
            models: dir.join("models"),
            subtitles: dir.join("subtitles"),
            data: dir.to_path_buf(),
        },
        source,
        source_tag: "t".into(),
        target: "it".into(),
        target_name: "Italian".into(),
        position: Arc::new(AtomicU64::new(0f64.to_bits())),
        stop: Arc::new(AtomicBool::new(false)),
        slot: Arc::new(ServerSlot::default()),
        save_next_to_video: true,
        feed: Arc::new(Feed::default()),
    }
}

fn local_backend(port: u16) -> Backend {
    Backend {
        port: Some(port),
        key: None,
        fixed_port: true,
    }
}

/// A fake chat server on loopback: answers `count` requests, each with `reply(request text)`
/// as the content (or raw response body if prefixed with `RAW `), and returns how many it saw.
fn chat_server(
    count: usize,
    reply: impl Fn(&str) -> String + Send + 'static,
) -> (u16, std::thread::JoinHandle<usize>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        let mut seen = 0;
        for stream in listener.incoming().take(count) {
            let mut stream = stream.unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                let n = stream.read(&mut buf).unwrap();
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).into_owned();
                if let Some(at) = text.find("\r\n\r\n") {
                    let length = text[..at]
                        .to_lowercase()
                        .split("content-length: ")
                        .nth(1)
                        .and_then(|l| l.split("\r\n").next())
                        .and_then(|l| l.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if got.len() >= at + 4 + length {
                        break;
                    }
                }
            }
            let answer = reply(&String::from_utf8_lossy(&got));
            let body = match answer.strip_prefix("RAW ") {
                Some(raw) => raw.to_string(),
                None => format!(
                    r#"{{"choices":[{{"message":{{"content":{}}}}}]}}"#,
                    serde_json::to_string(&answer).unwrap()
                ),
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            seen += 1;
        }
        seen
    });
    (port, handle)
}

#[test]
fn a_silent_run_that_finds_a_component_missing_is_not_ready_and_does_not_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let events = Events::new();
    let mut cfg = config(
        dir.path(),
        &events,
        Source::Generated { key: "k".into() },
        100.0,
    );
    // Inject a discrete GPU so run() passes hardware selection and reaches the missing-model branch.
    cfg.hardware = gpu_hardware();
    cfg.silent = true;
    let cap = models::capacity(&cfg.hardware, gpu::available_ram(), None);
    let plan = models::choose(cfg.choice, &cap).expect("discrete GPU must yield a viable plan");
    assert!(!logic::missing_translation_components(&cfg.dirs.models, plan.model).is_empty());
    assert_eq!(
        run(&cfg),
        TOutcome::NotReady,
        "the opt-in is not refused by a component that vanished"
    );
}

#[test]
fn only_a_lasting_reason_makes_a_run_a_refusal() {
    use models::CpuReason;
    assert_eq!(
        unavailable_outcome(Why::Cpu(CpuReason::LowFreeRam)),
        TOutcome::NotReady
    );
    for why in [
        Why::Cpu(CpuReason::NoAvx2),
        Why::Cpu(CpuReason::FewProcessors),
        Why::Cpu(CpuReason::LittleRam),
        Why::TooSlow,
        Why::NeedsGpu { gib_needed: 7.5 },
    ] {
        assert_eq!(unavailable_outcome(why), TOutcome::Declined, "{why:?}");
    }
}

/// A model is never deleted by a run that was cancelled, even when its cancellation came after the last check.
#[test]
fn a_cancelled_run_deletes_no_model() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("model.gguf");
    std::fs::write(&model, b"m").unwrap();
    let mut backend = Backend::default();
    assert!(!delete_model_after_stopping_server(
        &ServerSlot::default(),
        &AtomicBool::new(true),
        &mut backend,
        &model
    ));
    assert!(model.is_file());
    assert!(delete_model_after_stopping_server(
        &ServerSlot::default(),
        &AtomicBool::new(false),
        &mut backend,
        &model
    ));
    assert!(!model.exists());
}

/// A calibration run against a fake server that answers with `body`: its outcome and whether a verdict was sent.
fn calibrate_against(body: String, overridden: bool) -> (TOutcome, Vec<(Option<CpuCheck>, bool)>) {
    let dir = tempfile::tempdir().unwrap();
    let events = Events::new();
    let mut cfg = config(
        dir.path(),
        &events,
        Source::Generated { key: "k".into() },
        30.0,
    );
    cfg.hardware = cpu_hardware();
    cfg.setup_only = true;
    let plan = Plan {
        model: TranslationModel::Light,
        placement: Placement::Cpu,
    };
    let (port, served) = chat_server(1, move |_| format!("RAW {body}"));
    let mut backend = Backend {
        port: None,
        key: None,
        fixed_port: true,
    };
    let outcome = finish_with_calibration(
        &cfg,
        plan,
        CpuState::Untested,
        &mut backend,
        models::CALIBRATION_MAX_SECS,
        overridden,
        |_, _| Ok((port, None)),
        |_, _, _| panic!("a verdict that was not reached must not ask to delete"),
    );
    served.join().unwrap();
    let verdicts = events
        .drain()
        .into_iter()
        .filter_map(|e| match e {
            CoreEvent::Translate(TranslateEvent::Calibrated { check, persist, .. }) => {
                Some((check, persist))
            }
            _ => None,
        })
        .collect();
    (outcome, verdicts)
}

fn reply_body(content: &str, finish: &str) -> String {
    serde_json::json!({"choices": [{"message": {"content": content}, "finish_reason": finish}]})
        .to_string()
}

#[test]
fn a_verdict_needs_ten_nonempty_numbered_lines_from_a_complete_answer() {
    let ten = (1..=10)
        .map(|i| format!("{i}. Riga {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    // Ten numbered lines, but the server stopped at its token limit: no verdict.
    let (outcome, verdicts) = calibrate_against(reply_body(&ten, "length"), false);
    assert!(matches!(outcome, TOutcome::Failed(_)), "{outcome:?}");
    assert!(verdicts.is_empty());
    // An empty entry that prose would fill in: no verdict.
    let filled = ten.replace("5. Riga 5", "5.\nsome prose");
    let (outcome, verdicts) = calibrate_against(reply_body(&filled, "stop"), false);
    assert!(matches!(outcome, TOutcome::Failed(_)), "{outcome:?}");
    assert!(verdicts.is_empty());
    // Nine lines: no verdict.
    let nine = (1..=9)
        .map(|i| format!("{i}. Riga {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        calibrate_against(reply_body(&nine, "stop"), false)
            .1
            .is_empty()
    );
    // A complete answer gives a verdict that is saved.
    let (outcome, verdicts) = calibrate_against(reply_body(&ten, "stop"), false);
    assert_eq!(outcome, TOutcome::Complete);
    assert!(
        matches!(verdicts.as_slice(), [(Some(_), true)]),
        "{verdicts:?}"
    );
}

#[test]
fn an_overridden_calibration_gives_a_verdict_that_is_not_saved() {
    let ten = (1..=10)
        .map(|i| format!("{i}. Riga {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let (_, verdicts) = calibrate_against(reply_body(&ten, "stop"), true);
    assert!(
        matches!(verdicts.as_slice(), [(Some(_), false)]),
        "{verdicts:?}"
    );
}

#[test]
fn setup_without_a_file_stops_before_reading_subtitles() {
    let dir = tempfile::tempdir().unwrap();
    let events = Events::new();
    let mut cfg = config(
        dir.path(),
        &events,
        Source::Generated { key: "k".into() },
        100.0,
    );
    cfg.setup_only = true;
    cfg.media = PathBuf::new();
    assert_eq!(
        finish_setup(&cfg, default_plan(), &mut Backend::default()),
        TOutcome::Complete
    );
    assert!(!cfg.dirs.subtitles.exists());
}

#[test]
fn a_whole_translation_runs_against_a_local_service_and_resumes_complete() {
    let dir = tempfile::tempdir().unwrap();
    let srt = dir.path().join("a.srt");
    std::fs::write(
        &srt,
        "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n2\n00:00:40,000 --> 00:00:41,000\nBye\n\n",
    )
    .unwrap();
    let events = Events::new();
    let cfg = config(
        dir.path(),
        &events,
        Source::Track(TrackSource::Srt(srt)),
        60.0,
    );
    let (port, served) = chat_server(2, |request| {
        if request.contains("1. Hello") {
            "1. Ciao".into()
        } else {
            "1. Addio".into()
        }
    });
    assert_eq!(
        translate(&cfg, default_plan(), &mut local_backend(port)),
        TOutcome::Complete
    );
    assert_eq!(served.join().unwrap(), 2);
    let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
    let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
    let texts: Vec<_> = cache
        .cues()
        .iter()
        .map(|c| (c.start, c.text.as_str()))
        .collect();
    assert_eq!(texts, [(1.0, "Ciao"), (40.0, "Addio")]);
    assert!(cache.is_complete(60.0));
    let reported = events.drain();
    for (i, event) in reported.iter().enumerate() {
        if let CoreEvent::Translate(TranslateEvent::Progress { session, .. }) = event {
            assert!(
                matches!(reported.get(i + 1), Some(CoreEvent::Translate(TranslateEvent::Covered { session: s, .. })) if s == session)
            );
        }
    }
    // A second run finds everything done and asks nothing.
    assert_eq!(
        translate(&cfg, default_plan(), &mut local_backend(1)),
        TOutcome::Complete
    );
    let reported = events.drain();
    let ranges = reported.iter().find_map(|event| match event {
        CoreEvent::Translate(TranslateEvent::Covered { session, ranges })
            if *session == cfg.session =>
        {
            Some(ranges.as_slice())
        }
        _ => None,
    });
    assert_eq!(ranges, Some(cache.covered()));
}

#[test]
fn cache_lookup_finds_only_the_requested_translation_with_cues() {
    let dir = tempfile::tempdir().unwrap();
    let events = Events::new();
    let cfg = config(
        dir.path(),
        &events,
        Source::Generated { key: "gen0".into() },
        60.0,
    );
    let lookup =
        |target, source_tag| check_cache(&cfg.dirs, &cfg.media, target, source_tag, cfg.duration);
    assert_eq!(lookup("it", "t"), None);

    std::fs::create_dir_all(&cfg.dirs.subtitles).unwrap();
    let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
    let mut cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
    cache.add_chunk((0.0, 10.0), Vec::new()).unwrap();
    assert_eq!(lookup("it", "t"), None);

    cache
        .add_chunk((10.0, 20.0), vec![Cue::new(11.0, 12.0, "Ciao")])
        .unwrap();
    assert_eq!(
        lookup("IT", "t"),
        Some((cache.srt_path().to_path_buf(), false))
    );
    cache.mark_complete().unwrap();
    assert_eq!(
        lookup("it", "t"),
        Some((cache.srt_path().to_path_buf(), true))
    );
    assert_eq!(lookup("en", "t"), None);
    assert_eq!(lookup("it", "e3"), None);
}

#[test]
fn a_final_failure_stops_the_translation_without_retrying() {
    let dir = tempfile::tempdir().unwrap();
    let srt = dir.path().join("a.srt");
    std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
    let events = Events::new();
    let cfg = config(
        dir.path(),
        &events,
        Source::Track(TrackSource::Srt(srt)),
        60.0,
    );
    let (port, served) = chat_server(1, |_| "RAW not-json".into());
    assert_eq!(
        translate(&cfg, default_plan(), &mut local_backend(port)),
        TOutcome::Failed(TFail::Service(logic::TranslateFail::Other))
    );
    assert_eq!(served.join().unwrap(), 1);
}

#[test]
fn a_404_from_the_local_server_stops_after_a_single_attempt() {
    use std::io::{Read, Write};
    use std::sync::atomic::AtomicUsize;

    let dir = tempfile::tempdir().unwrap();
    let srt = dir.path().join("a.srt");
    std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
    let events = Events::new();
    let cfg = config(
        dir.path(),
        &events,
        Source::Track(TrackSource::Srt(srt)),
        60.0,
    );

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let attempts = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicBool::new(false));
    let (attempts_srv, done_srv) = (Arc::clone(&attempts), Arc::clone(&done));
    let handle = std::thread::spawn(move || {
        for stream in listener.incoming() {
            if done_srv.load(Ordering::SeqCst) {
                break;
            }
            let Ok(mut stream) = stream else { break };
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).into_owned();
                if let Some(at) = text.find("\r\n\r\n") {
                    let length = text[..at]
                        .to_lowercase()
                        .split("content-length: ")
                        .nth(1)
                        .and_then(|l| l.split("\r\n").next())
                        .and_then(|l| l.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if got.len() >= at + 4 + length {
                        break;
                    }
                }
            }
            attempts_srv.fetch_add(1, Ordering::SeqCst);
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found");
        }
    });

    let outcome = translate(&cfg, default_plan(), &mut local_backend(port));
    done.store(true, Ordering::SeqCst);
    let _ = std::net::TcpStream::connect(("127.0.0.1", port));
    handle.join().unwrap();

    assert_eq!(
        outcome,
        TOutcome::Failed(TFail::Service(logic::TranslateFail::Server(404)))
    );
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        1,
        "HTTP 404 must stop at once without retrying"
    );
}

/// A generated entry with the lines of `0..60` s of a 100 s file; the generation is not running.
fn generated_entry(cfg: &Config, key: &str) {
    std::fs::create_dir_all(&cfg.dirs.subtitles).unwrap();
    let mut generated = SubtitleCache::open(&cfg.dirs.subtitles, key, &cfg.media);
    generated
        .add_chunk(
            (0.0, 60.0),
            vec![Cue::new(1.0, 2.0, "Hello"), Cue::new(50.0, 51.0, "Bye")],
        )
        .unwrap();
}

#[test]
fn a_translation_that_caught_up_with_stopped_generation_ends_and_does_not_poll() {
    let dir = tempfile::tempdir().unwrap();
    let events = Events::new();
    let cfg = config(
        dir.path(),
        &events,
        Source::Generated { key: "gen0".into() },
        100.0,
    );
    generated_entry(&cfg, "gen0");
    // The lines are 30 s chunks apart: one request each.
    let (port, served) = chat_server(2, |request| {
        if request.contains("1. Hello") {
            "1. Ciao".into()
        } else {
            "1. Addio".into()
        }
    });
    let began = Instant::now();
    assert_eq!(
        translate(&cfg, default_plan(), &mut local_backend(port)),
        TOutcome::UpTo,
        "what exists is translated, then it ends"
    );
    assert!(began.elapsed() < Duration::from_secs(10));
    assert_eq!(served.join().unwrap(), 2);
    let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
    let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
    assert_eq!(
        cache
            .cues()
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>(),
        ["Ciao", "Addio"]
    );
    assert_eq!(cache.covered(), [(0.0, 60.0)]);
    assert!(
        !cache.is_complete(100.0),
        "not marked complete: more text may come"
    );
}

#[test]
fn a_translation_follows_running_generation_and_goes_on_when_it_grows() {
    let dir = tempfile::tempdir().unwrap();
    let events = Events::new();
    let cfg = config(
        dir.path(),
        &events,
        Source::Generated { key: "gen1".into() },
        100.0,
    );
    generated_entry(&cfg, "gen1");
    let run_id = cfg.feed.started();
    cfg.feed.entry(run_id, "gen1");
    let (port, served) = chat_server(3, |request| {
        if request.contains("1. Hello") {
            "1. Ciao".into()
        } else if request.contains("1. Bye") {
            "1. Addio".into()
        } else {
            "1. Ancora".into()
        }
    });
    let (feed, subtitles, media) = (
        Arc::clone(&cfg.feed),
        cfg.dirs.subtitles.clone(),
        cfg.media.clone(),
    );
    let more = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(600));
        let mut generated = SubtitleCache::open(&subtitles, "gen1", &media);
        generated
            .add_chunk((60.0, 100.0), vec![Cue::new(70.0, 71.0, "Again")])
            .unwrap();
        generated.mark_complete().unwrap();
        feed.grew();
        feed.ended(run_id);
    });
    assert_eq!(
        translate(&cfg, default_plan(), &mut local_backend(port)),
        TOutcome::Complete
    );
    more.join().unwrap();
    assert_eq!(served.join().unwrap(), 3);
}

#[test]
fn a_stopped_run_never_writes_after_a_new_one_took_over() {
    let dir = tempfile::tempdir().unwrap();
    let srt = dir.path().join("a.srt");
    std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
    let events = Events::new();
    let cfg = config(
        dir.path(),
        &events,
        Source::Track(TrackSource::Srt(srt)),
        60.0,
    );
    // The service answers while the run is cancelled: the answer must not reach the cache.
    let stop = Arc::clone(&cfg.stop);
    let (port, served) = chat_server(1, move |_| {
        stop.store(true, Ordering::SeqCst);
        "1. Ciao".into()
    });
    assert_eq!(
        translate(&cfg, default_plan(), &mut local_backend(port)),
        TOutcome::Cancelled
    );
    served.join().unwrap();
    let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
    assert!(
        SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media)
            .cues()
            .is_empty()
    );
}

#[test]
fn a_line_the_model_cannot_give_back_is_kept_but_not_counted_as_done_and_tried_a_couple_of_times() {
    let dir = tempfile::tempdir().unwrap();
    let srt = dir.path().join("a.srt");
    std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:03,000\nHello\n\n").unwrap();
    let events = Events::new();
    let cfg = config(
        dir.path(),
        &events,
        Source::Track(TrackSource::Srt(srt)),
        30.0,
    );
    // Every answer is nonsense: batch and single line both fail, in each of the two tries.
    let (port, served) = chat_server(4, |_| "5. wrong number".into());
    assert_eq!(
        translate(&cfg, default_plan(), &mut local_backend(port)),
        TOutcome::UpTo
    );
    assert_eq!(
        served.join().unwrap(),
        4,
        "two tries of two requests, then it gives up for this run"
    );
    let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
    let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
    assert_eq!(
        cache
            .cues()
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>(),
        ["Hello"],
        "shown untranslated"
    );
    assert!(!cache.is_complete(30.0), "so that a later run tries again");
    assert_eq!(cache.covered(), [(0.0, 1.0), (3.0, 30.0)]);
    // A later run gets it right and completes the entry, replacing the original text.
    let (port, served) = chat_server(1, |_| "1. Ciao".into());
    assert_eq!(
        translate(&cfg, default_plan(), &mut local_backend(port)),
        TOutcome::Complete
    );
    served.join().unwrap();
    let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
    assert_eq!(
        cache
            .cues()
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>(),
        ["Ciao"]
    );
    assert!(cache.is_complete(30.0));
}

#[test]
fn a_complete_cache_hit_is_served_without_the_model() {
    let dir = tempfile::tempdir().unwrap();
    let events = Events::new();
    let mut cfg = config(
        dir.path(),
        &events,
        Source::Generated { key: "gen0".into() },
        60.0,
    );
    cfg.hardware = unfit_hardware();
    cfg.silent = true;
    assert!(!cfg.dirs.models.exists(), "no model or engine is installed");

    std::fs::create_dir_all(&cfg.dirs.subtitles).unwrap();
    let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
    let mut cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
    cache
        .add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "Ciao")])
        .unwrap();
    // Partial cache still needs new work, which the unfit PC cannot do.
    assert_eq!(run(&cfg), TOutcome::Declined);

    // Once complete, the cached translation is served without any model or hardware check.
    cache.mark_complete().unwrap();
    events.drain();
    assert_eq!(run(&cfg), TOutcome::Complete);
    let reported = events.drain();
    let expected_srt = cache.srt_path().to_path_buf();
    assert!(reported.iter().any(|e| matches!(
        e,
        CoreEvent::Translate(TranslateEvent::Track { session: 1, srt }) if *srt == expected_srt
    )));
    assert!(reported.iter().any(|e| matches!(
        e,
        CoreEvent::Translate(TranslateEvent::Progress {
            session: 1,
            percent: 100
        })
    )));
}

#[test]
fn new_cues_record_the_model_id_in_the_sidecar() {
    let dir = tempfile::tempdir().unwrap();
    let srt = dir.path().join("a.srt");
    std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
    let events = Events::new();
    let cfg = config(
        dir.path(),
        &events,
        Source::Track(TrackSource::Srt(srt)),
        30.0,
    );
    let plan = Plan {
        model: TranslationModel::Accurate,
        placement: Placement::Gpu,
    };
    let saw_model = Arc::new(AtomicBool::new(false));
    let saw_model_srv = Arc::clone(&saw_model);
    let (port, served) = chat_server(1, move |request| {
        if request.contains(TranslationModel::Accurate.id()) && !request.contains("\"gemma\"") {
            saw_model_srv.store(true, Ordering::SeqCst);
        }
        "1. Ciao".into()
    });
    assert_eq!(
        translate(&cfg, plan, &mut local_backend(port)),
        TOutcome::Complete
    );
    served.join().unwrap();
    assert!(
        saw_model.load(Ordering::SeqCst),
        "request must carry the active model id, not gemma"
    );

    // Cache key does not include the model; the sidecar records the model id and target language.
    let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
    let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
    assert_eq!(cache.model(), TranslationModel::Accurate.id());
    assert_eq!(cache.language(), Some("it"));
}

#[test]
fn calibration_reuses_the_server_on_success() {
    let dir = tempfile::tempdir().unwrap();
    let srt = dir.path().join("a.srt");
    std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
    let events = Events::new();
    let mut cfg = config(
        dir.path(),
        &events,
        Source::Track(TrackSource::Srt(srt)),
        30.0,
    );
    cfg.hardware = cpu_hardware();
    let plan = Plan {
        model: TranslationModel::Light,
        placement: Placement::Cpu,
    };

    let cal_reply = (1..=10)
        .map(|i| format!("{i}. Riga {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let (port, served) = chat_server(2, move |request| {
        if request.contains(lanterna_core::speech::model_policy::CALIBRATION_LINES[0]) {
            assert!(
                request.contains(lanterna_core::speech::model_policy::CALIBRATION_LINES[9]),
                "all 10 calibration lines must be sent"
            );
            assert!(request.contains(TranslationModel::Light.id()));
            cal_reply.clone()
        } else {
            assert!(request.contains("1. Hello"));
            "1. Ciao".into()
        }
    });

    let mut starts = 0usize;
    let mut backend = Backend {
        port: None,
        key: None,
        fixed_port: true,
    };
    let outcome = finish_with_calibration(
        &cfg,
        plan,
        CpuState::Untested,
        &mut backend,
        models::CALIBRATION_MAX_SECS,
        false,
        |_cfg, p| {
            assert_eq!(p, plan);
            starts += 1;
            Ok((port, None))
        },
        |_, _, _| panic!("passing calibration must not ask to delete"),
    );
    assert_eq!(outcome, TOutcome::Complete);
    assert_eq!(
        starts, 1,
        "calibration and translation share a single llama-server"
    );
    assert_eq!(served.join().unwrap(), 2);

    let calibrated = events.drain().into_iter().find_map(|e| match e {
        CoreEvent::Translate(TranslateEvent::Calibrated {
            session: 1,
            check,
            persist: true,
        }) => check,
        _ => None,
    });
    let check = calibrated.expect("passing calibration must emit a check to save");
    assert_eq!(check.cpu, "AMD Ryzen 5 3600");
    assert_eq!(check.model, TranslationModel::Light.id());
    assert_eq!(check.limit, models::CALIBRATION_MAX_SECS);
    assert!(check.secs <= check.limit);

    // An aborted calibration (invalid response) is not TooSlow, saves nothing, and does not ask to delete.
    let (bad_port, bad_served) = chat_server(1, |_| "RAW not-json".into());
    let mut bad_backend = Backend {
        port: None,
        key: None,
        fixed_port: true,
    };
    let bad_outcome = finish_with_calibration(
        &cfg,
        plan,
        CpuState::Untested,
        &mut bad_backend,
        models::CALIBRATION_MAX_SECS,
        false,
        |_, _| Ok((bad_port, None)),
        |_, _, _| panic!("aborted calibration must not ask to delete"),
    );
    bad_served.join().unwrap();
    assert_eq!(
        bad_outcome,
        TOutcome::Failed(TFail::Service(logic::TranslateFail::Other))
    );
    assert!(
        !events
            .drain()
            .iter()
            .any(|e| matches!(e, CoreEvent::Translate(TranslateEvent::Calibrated { .. }))),
        "aborted calibration must not save a verdict"
    );
}

#[test]
fn the_model_is_deleted_only_after_the_server_has_stopped() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = tempfile::tempdir().unwrap();
    let engine_dir = catalog::LLAMA_SERVER.install_dir(dir.path());
    let model_dir = catalog::HY_MT3_LIGHT.install_dir(dir.path());
    std::fs::create_dir_all(&engine_dir).unwrap();
    std::fs::create_dir_all(&model_dir).unwrap();
    let engine_path = catalog::LLAMA_SERVER.main_file(dir.path());
    let model_path = catalog::HY_MT3_LIGHT.main_file(dir.path());
    std::fs::write(&engine_path, b"engine").unwrap();
    std::fs::write(&model_path, b"model-bytes").unwrap();

    // Hand an exclusively opened handle on the model file to a real child process in ServerSlot
    // (and drop our own handle when `Server::start` returns) so only the running child keeps
    // the model file undeletable, just like llama-server mapping the GGUF file.
    let held = std::fs::OpenOptions::new()
        .write(true)
        .share_mode(0)
        .open(&model_path)
        .unwrap();
    let system = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| "C:/Windows".into());
    let ping = system.join("System32").join("PING.EXE");
    let args: Vec<std::ffi::OsString> = ["-n", "30", "127.0.0.1"].map(Into::into).to_vec();
    let slot = ServerSlot::default();
    slot.set(Server::start(&ping, &args, &[], Some(held)).unwrap());
    let mut backend = Backend {
        port: Some(9999),
        key: None,
        fixed_port: false,
    };

    assert!(
        std::fs::remove_file(&model_path).is_err(),
        "while the server child is alive, deleting the locked model file must fail"
    );

    let stop = AtomicBool::new(false);
    assert!(delete_model_after_stopping_server(
        &slot,
        &stop,
        &mut backend,
        &model_path
    ));
    assert!(slot.exited() && !slot.is_running());
    assert_eq!(backend.port, None);
    assert!(
        !model_path.exists(),
        "model file must be deleted once the server stopped"
    );
    assert!(
        engine_path.is_file(),
        "llama-server engine must not be deleted"
    );
}

#[test]
fn legacy_model_is_deleted_only_after_the_new_one_is_verified() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = tempfile::tempdir().unwrap();
    let tr_dir = dir.path().join("translation");
    std::fs::create_dir_all(&tr_dir).unwrap();
    let legacy = tr_dir.join(catalog::LEGACY_TRANSLATION_FILES[0]);
    let legacy_bytes = b"old gemma model data";
    std::fs::write(&legacy, legacy_bytes).unwrap();

    let good_payload = b"hello world";
    let fake_model = Component {
        size: good_payload.len() as u64,
        sha256: "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9",
        ..catalog::HY_MT3_LIGHT
    };
    let new_model_path = fake_model.main_file(dir.path());

    // 1. New model has the right byte size but wrong SHA-256 -> Gemma stays.
    std::fs::write(&new_model_path, b"hello there").unwrap();
    assert!(
        fake_model.installed(dir.path()),
        "size-only installed() passes"
    );
    let go = AtomicBool::new(false);
    assert_eq!(
        cleanup_legacy_if_verified(dir.path(), &fake_model, false, &go),
        0
    );
    assert!(
        legacy.is_file(),
        "size alone must never delete the legacy model"
    );

    // 2. Cancelled download -> Gemma stays.
    assert_eq!(logic::cleanup_legacy(dir.path(), false), 0);
    assert!(legacy.is_file());

    // 3. Locked legacy file does not fail or panic, and returns 0.
    std::fs::write(&new_model_path, good_payload).unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&legacy)
        .unwrap();
    assert_eq!(
        cleanup_legacy_if_verified(dir.path(), &fake_model, false, &go),
        0
    );
    assert!(legacy.is_file());
    drop(lock);

    // A cancellation that came while the new model was being verified keeps the old one.
    let cancelled = AtomicBool::new(true);
    assert_eq!(
        cleanup_legacy_if_verified(dir.path(), &fake_model, false, &cancelled),
        0
    );
    assert_eq!(
        cleanup_legacy_if_verified(dir.path(), &fake_model, true, &cancelled),
        0
    );
    assert!(
        legacy.is_file(),
        "a cancelled run must not delete the legacy model"
    );

    // A model that is not there any more is not "just downloaded" either.
    std::fs::remove_file(&new_model_path).unwrap();
    assert_eq!(
        cleanup_legacy_if_verified(dir.path(), &fake_model, true, &go),
        0
    );
    assert!(legacy.is_file());
    std::fs::write(&new_model_path, good_payload).unwrap();

    // 4. Verified new model + unlocked legacy file -> Gemma is deleted and its size returned.
    assert_eq!(
        cleanup_legacy_if_verified(dir.path(), &fake_model, false, &go),
        legacy_bytes.len() as u64
    );
    assert!(!legacy.exists());
    assert!(logic::legacy_translation_files(dir.path()).is_empty());
}

#[test]
fn the_tag_of_a_subtitle_file_ignores_the_case_and_the_separators_of_its_path() {
    assert_eq!(
        file_tag(std::path::Path::new("C:/a.srt")),
        file_tag(std::path::Path::new("c:\\A.srt"))
    );
}
