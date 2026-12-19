use super::*;
use crate::speech::logic::Gpu;
use crate::strings::Lang;

#[test]
fn the_translation_entry_depends_on_target_and_source() {
    assert_eq!(cache_tag("IT", "gen"), "tr-it-gen");
    assert_ne!(cache_tag("it", "emb3"), cache_tag("it", "emb4"));
    // A generated source is told apart by the key of its own entry (spoken language, audio track).
    assert_ne!(
        cache_tag("it", "0123456789abcdef"),
        cache_tag("it", "fedcba9876543210")
    );
    assert_ne!(file_tag(Path::new("/a.srt")), file_tag(Path::new("/b.srt")));
}

#[test]
fn an_edited_subtitle_file_is_translated_again() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.srt");
    std::fs::write(&file, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
    let first = file_tag(&file);
    assert_eq!(
        first,
        file_tag(&file),
        "stable while the file does not change"
    );
    std::fs::write(&file, "1\n00:00:01,000 --> 00:00:02,000\nHello there\n\n").unwrap();
    assert_ne!(first, file_tag(&file), "the size changed");
    // Same size, later modification time.
    let second = file_tag(&file);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(3600))
        .unwrap();
    assert_ne!(second, file_tag(&file), "the modification time changed");
}

#[test]
fn the_confirmation_names_the_parts_the_size_and_the_folder() {
    strings::set_language(Lang::En);
    let text = confirm_text(
        &[&catalog::LLAMA_SERVER, &catalog::HY_MT3_LIGHT],
        Path::new("/models"),
    );
    assert!(
        text.contains("31 MB") && text.contains("1348 MB") && text.contains("1379 MB"),
        "{text}"
    );
    assert!(text.contains("/models") && !text.contains("http"), "{text}");
}

fn config(dir: &std::path::Path, events: &Arc<Events>, source: Source, duration: f64) -> Config {
    let media = dir.join("film.mkv");
    std::fs::write(&media, b"x").unwrap();
    Config {
        session: 1,
        events: Arc::clone(events),
        media,
        duration,
        ffmpeg: "no-ffmpeg".into(),
        dirs: Dirs {
            models: dir.join("models"),
            subtitles: dir.join("subtitles"),
            data: dir.to_path_buf(),
        },
        test_server: None,
        source,
        source_tag: "t".into(),
        target: "it".into(),
        target_name: "Italian".into(),
        position: Arc::new(AtomicU64::new(0f64.to_bits())),
        stop: Arc::new(AtomicBool::new(false)),
        slot: Arc::new(ServerSlot::default()),
        feed: Arc::new(Feed::default()),
        setup_only: false,
        silent: false,
        choice: TranslationChoice::Auto,
        hardware: super::super::gpu::test_hardware(super::super::logic::Gpu::Discrete, 12),
        cpu_check: None,
        force_calibration: false,
    }
}

fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A fake chat service on a local port: answers `count` requests, each with `reply(request text)`
/// as the content (or with the status the reply starts with, `401 ...`), and returns how many it saw.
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
            let (status, body) = match answer.strip_prefix("401 ") {
                Some(rest) => ("401 Unauthorized", rest.to_string()),
                // A whole answer body, with the finish reason and all.
                None if answer.starts_with("RAW ") => ("200 OK", answer[4..].to_string()),
                None => (
                    "200 OK",
                    format!(
                        r#"{{"choices":[{{"message":{{"content":{}}}}}]}}"#,
                        json_string(&answer)
                    ),
                ),
            };
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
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
fn a_whole_translation_runs_against_a_local_service_and_resumes_complete() {
    let dir = tempfile::tempdir().unwrap();
    let srt = dir.path().join("a.srt");
    std::fs::write(
        &srt,
        "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n2\n00:00:40,000 --> 00:00:41,000\nBye\n\n",
    )
    .unwrap();
    let events = Events::new();
    let mut cfg = config(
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
    cfg.test_server = Some(port);
    assert_eq!(run(&cfg), TOutcome::Complete);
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
    // A second run finds everything done and asks nothing.
    cfg.test_server = Some(1);
    assert_eq!(run(&cfg), TOutcome::Complete);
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
    let mut cfg = config(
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
    cfg.test_server = Some(port);
    let began = Instant::now();
    assert_eq!(
        run(&cfg),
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
    let mut cfg = config(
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
    cfg.test_server = Some(port);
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
    assert_eq!(run(&cfg), TOutcome::Complete);
    more.join().unwrap();
    assert_eq!(served.join().unwrap(), 3);
}

#[test]
fn a_stopped_run_never_writes_after_a_new_one_took_over() {
    let dir = tempfile::tempdir().unwrap();
    let srt = dir.path().join("a.srt");
    std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n").unwrap();
    let events = Events::new();
    let mut cfg = config(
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
    cfg.test_server = Some(port);
    assert_eq!(run(&cfg), TOutcome::Cancelled);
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
    let mut cfg = config(
        dir.path(),
        &events,
        Source::Track(TrackSource::Srt(srt)),
        30.0,
    );
    // Every answer is nonsense: batch and single line both fail, in each of the two tries.
    let (port, served) = chat_server(4, |_| "5. wrong number".into());
    cfg.test_server = Some(port);
    assert_eq!(run(&cfg), TOutcome::UpTo);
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
    cfg.test_server = Some(port);
    assert_eq!(run(&cfg), TOutcome::Complete);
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
fn the_local_engine_is_unavailable_without_a_program_or_a_published_download() {
    let models = Path::new("/models");
    let found = engine::Engine {
        exe: "/usr/bin/llama-server".into(),
        gpu: true,
    };
    assert!(matches!(
        local_plan(Resolution::Found(found), models),
        LocalPlan::Ready { download: None, .. }
    ));
    // An engine that is not pinned (not published) counts as no engine at all.
    let unpublished: &'static Component = Box::leak(Box::new(Component {
        size: catalog::UNPINNED_SIZE,
        ..catalog::LLAMA_SERVER_LINUX_X86_64
    }));
    assert!(!unpublished.is_pinned());
    assert!(matches!(
        local_plan(Resolution::Download(unpublished), models),
        LocalPlan::Unavailable
    ));
    assert!(matches!(
        local_plan(Resolution::Unavailable, models),
        LocalPlan::Unavailable
    ));
    let pinned: &'static Component = &catalog::LLAMA_SERVER;
    match local_plan(Resolution::Download(pinned), models) {
        LocalPlan::Ready { exe, download } => {
            assert_eq!(exe, pinned.main_file(models));
            assert_eq!(download.map(|c| c.id), Some(pinned.id));
        }
        LocalPlan::Unavailable => panic!("a pinned component can be downloaded"),
    }
}

fn weak_hardware() -> Arc<Hardware> {
    let mut hw = (*gpu::test_hardware(Gpu::None, 0)).clone();
    hw.cpu.avx2 = false;
    Arc::new(hw)
}

fn asked(events: &Arc<Events>) -> Vec<super::super::Question> {
    events
        .take()
        .into_iter()
        .filter_map(|e| match e {
            SpeechEvent::Ask { question, .. } => Some(question),
            _ => None,
        })
        .collect()
}

#[test]
fn a_run_on_a_computer_that_cannot_translate_says_why_and_declines() {
    let dir = tempfile::tempdir().unwrap();
    let events = Events::new();
    let mut cfg = config(
        dir.path(),
        &events,
        Source::Generated { key: "k".into() },
        100.0,
    );
    cfg.hardware = weak_hardware();
    // Nobody answers: the question ends with "no" as soon as the run is stopped.
    let stop = Arc::clone(&cfg.stop);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        stop.store(true, Ordering::SeqCst);
    });
    // The engine can always be had (found or downloadable): the refusal is about the hardware.
    assert_eq!(run(&cfg), TOutcome::Declined);
    let questions = asked(&events);
    assert_eq!(questions.len(), 1);
    assert!(questions[0].translation && questions[0].kind == AskKind::Ok);
    assert!(
        questions[0]
            .text
            .contains(&unavailable_reason_text(Why::Cpu(
                models::CpuReason::NoAvx2
            ))),
        "{}",
        questions[0].text
    );
}

#[test]
fn a_silent_run_never_asks_and_only_a_lasting_reason_is_a_refusal() {
    let dir = tempfile::tempdir().unwrap();
    let events = Events::new();
    let mut cfg = config(
        dir.path(),
        &events,
        Source::Generated { key: "k".into() },
        100.0,
    );
    cfg.silent = true;
    cfg.hardware = weak_hardware();
    assert_eq!(run(&cfg), TOutcome::Declined);
    assert!(asked(&events).is_empty());
    // Little free memory right now is not a refusal of the user.
    assert_eq!(
        unavailable_outcome(Why::Cpu(models::CpuReason::LowFreeRam)),
        TOutcome::NotReady
    );
    for why in [
        Why::TooSlow,
        Why::NeedsGpu { gib_needed: 7.5 },
        Why::Cpu(models::CpuReason::NoAvx2),
    ] {
        assert_eq!(unavailable_outcome(why), TOutcome::Declined);
    }
    // A model that is gone when a silent run starts is not ready, and nothing is asked.
    cfg.hardware = gpu::test_hardware(Gpu::Discrete, 12);
    assert_eq!(run(&cfg), TOutcome::NotReady);
    assert!(asked(&events).is_empty());
}

fn cpu_plan() -> Plan {
    Plan {
        model: catalog::TranslationModel::Light,
        placement: Placement::Cpu,
    }
}

fn reply_body(content: &str, finish: &str) -> String {
    format!(
        r#"{{"choices":[{{"message":{{"content":{}}},"finish_reason":"{finish}"}}]}}"#,
        json_string(content)
    )
}

fn ten_lines() -> String {
    (1..=10)
        .map(|i| format!("{i}. Riga {i}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What a processor check did: how the run ended, the verdicts it sent (check, persist) and
/// whether it asked about deleting the model and then reported the files changed.
struct Checked {
    outcome: TOutcome,
    verdicts: Vec<(Option<CpuCheck>, bool)>,
    asked_and_changed: bool,
}

/// Runs the processor check against a server that answers `body`.
fn calibrate_against(
    body: String,
    (limit, overridden): (f64, bool),
    delete: bool,
    dir: &std::path::Path,
) -> Checked {
    let events = Events::new();
    let mut cfg = config(dir, &events, Source::Generated { key: "k".into() }, 30.0);
    cfg.hardware = gpu::test_hardware(Gpu::None, 0);
    cfg.setup_only = true;
    let (port, served) = chat_server(1, move |_| format!("RAW {body}"));
    let client = ChatClient::new(
        Arc::new(LocalHttp),
        &format!("http://127.0.0.1:{port}"),
        "m",
    );
    let mut backend = Backend::Fixed(client);
    let asked = std::cell::Cell::new(false);
    let outcome = finish_with_calibration(
        &cfg,
        cpu_plan(),
        CpuState::Untested,
        &mut backend,
        (limit, overridden),
        |_, _, _| {
            asked.set(true);
            delete
        },
    );
    served.join().unwrap();
    let events_seen = events.take();
    let verdicts = events_seen
        .iter()
        .filter_map(|e| match e {
            SpeechEvent::Translate(TranslateEvent::Calibrated { check, persist, .. }) => {
                Some((check.clone(), *persist))
            }
            _ => None,
        })
        .collect();
    let changed = events_seen
        .iter()
        .any(|e| matches!(e, SpeechEvent::Translate(TranslateEvent::ModelsChanged)));
    Checked {
        outcome,
        verdicts,
        asked_and_changed: asked.get() && changed,
    }
}

#[test]
fn a_verdict_needs_ten_nonempty_numbered_lines_from_a_complete_answer() {
    let dir = tempfile::tempdir().unwrap();
    let run = |body: String| {
        let checked = calibrate_against(body, (20.0, false), false, dir.path());
        (checked.outcome, checked.verdicts)
    };
    // Ten numbered lines, but the server stopped at its token limit: no verdict.
    let (outcome, verdicts) = run(reply_body(&ten_lines(), "length"));
    assert!(matches!(outcome, TOutcome::Failed(_)), "{outcome:?}");
    assert!(verdicts.is_empty());
    // An empty entry that prose would fill in: no verdict.
    let filled = ten_lines().replace("5. Riga 5", "5.\nsome prose");
    let (outcome, verdicts) = run(reply_body(&filled, "stop"));
    assert!(matches!(outcome, TOutcome::Failed(_)), "{outcome:?}");
    assert!(verdicts.is_empty());
    // A complete answer gives a verdict that is saved.
    let (outcome, verdicts) = run(reply_body(&ten_lines(), "stop"));
    assert_eq!(outcome, TOutcome::Complete);
    match verdicts.as_slice() {
        [(Some(check), true)] => {
            assert_eq!(check.cpu, "Test CPU");
            assert_eq!(check.model, catalog::TranslationModel::Light.id());
            assert_eq!(check.limit, 20.0);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_verdict_under_the_debug_override_is_not_saved() {
    let dir = tempfile::tempdir().unwrap();
    let verdicts = calibrate_against(
        reply_body(&ten_lines(), "stop"),
        (20.0, true),
        false,
        dir.path(),
    )
    .verdicts;
    assert!(
        matches!(verdicts.as_slice(), [(Some(_), false)]),
        "{verdicts:?}"
    );
}

#[test]
fn a_too_slow_processor_offers_to_delete_the_model_and_ends_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let model = cpu_plan()
        .model
        .component()
        .main_file(&dir.path().join("models"));
    std::fs::create_dir_all(model.parent().unwrap()).unwrap();
    // A limit nobody can meet: the verdict is "too slow".
    for (delete, kept) in [(false, true), (true, false)] {
        std::fs::write(&model, b"model").unwrap();
        let checked = calibrate_against(
            reply_body(&ten_lines(), "stop"),
            (1e-9, false),
            delete,
            dir.path(),
        );
        assert_eq!(checked.outcome, TOutcome::TooSlow);
        assert!(matches!(checked.verdicts.as_slice(), [(Some(c), true)] if c.secs > c.limit));
        assert_eq!(model.exists(), kept, "delete answer {delete}");
        assert_eq!(checked.asked_and_changed, delete);
    }
}

#[test]
fn the_old_model_goes_only_after_the_new_one_is_verified_and_the_run_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let old = root
        .join("translation")
        .join(catalog::LEGACY_TRANSLATION_FILES[0]);
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    let new = catalog::HY_MT3_LIGHT.main_file(root);
    std::fs::create_dir_all(new.parent().unwrap()).unwrap();
    let stop = AtomicBool::new(false);
    std::fs::write(&old, b"old").unwrap();
    // A file that is there but is not the pinned one never counts as verified.
    std::fs::write(&new, b"not the model").unwrap();
    assert_eq!(
        cleanup_legacy_if_verified(root, &catalog::HY_MT3_LIGHT, false, &stop),
        0
    );
    assert!(old.exists());
    // Just downloaded (and so verified by the download), but the run was stopped meanwhile.
    stop.store(true, Ordering::SeqCst);
    assert_eq!(
        cleanup_legacy_if_verified(root, &catalog::HY_MT3_LIGHT, true, &stop),
        0
    );
    assert!(old.exists());
    stop.store(false, Ordering::SeqCst);
    assert_eq!(
        cleanup_legacy_if_verified(root, &catalog::HY_MT3_LIGHT, true, &stop),
        3
    );
    assert!(!old.exists());
}

#[test]
fn the_confirmation_names_the_old_model_only_when_it_exists() {
    let dir = tempfile::tempdir().unwrap();
    strings::set_language(strings::Lang::En);
    let parts: Vec<&Component> = vec![&catalog::LLAMA_SERVER, &catalog::HY_MT3_ACCURATE];
    let text = confirm_text(&parts, dir.path());
    assert!(
        text.contains("Translation model, accurate (Hy-MT3 7B)"),
        "{text}"
    );
    assert!(!text.contains("old translation model"), "{text}");
    let old = dir
        .path()
        .join("translation")
        .join(catalog::LEGACY_TRANSLATION_FILES[0]);
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, vec![0u8; 3 * 1024 * 1024]).unwrap();
    let text = confirm_text(&parts, dir.path());
    assert!(
        text.contains("The old translation model (3 MB) will be deleted"),
        "{text}"
    );
}

#[test]
fn a_model_is_deleted_only_after_the_server_has_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("m.gguf");
    std::fs::write(&file, b"x").unwrap();
    let slot = ServerSlot::default();
    let stop = AtomicBool::new(false);
    let mut backend = Backend::Local {
        exe: "llama-server".into(),
        plan: cpu_plan(),
        port: Some(1234),
    };
    let sleeper = Server::start(Path::new("/bin/sleep"), &["30".into()], &[], None).unwrap();
    let pid = sleeper.pid();
    slot.set(sleeper);
    assert!(delete_model_after_stopping_server(
        &slot,
        &stop,
        &mut backend,
        &file
    ));
    assert!(!file.exists());
    assert!(!slot.is_running());
    assert!(matches!(backend, Backend::Local { port: None, .. }));
    // The process is gone (waited for), not merely asked to leave.
    // SAFETY: signal 0 only checks whether the process exists.
    assert_ne!(unsafe { libc::kill(pid as i32, 0) }, 0);
    // A run cancelled meanwhile deletes nothing.
    std::fs::write(&file, b"x").unwrap();
    stop.store(true, Ordering::SeqCst);
    assert!(!delete_model_after_stopping_server(
        &slot,
        &stop,
        &mut backend,
        &file
    ));
    assert!(file.exists());
}
