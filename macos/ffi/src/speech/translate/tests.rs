use super::*;
use crate::speech::gpu;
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
    assert!(
        text.contains("/models") && text.contains("Hy-MT3"),
        "{text}"
    );
    assert!(text.contains("1.8B") && !text.contains("7B"), "{text}");
    let accurate = confirm_text(&[&catalog::HY_MT3_ACCURATE], Path::new("/models"));
    assert!(accurate.contains("7B") && accurate.contains("5146 MB"), "{accurate}");
    assert!(!accurate.contains("will be deleted"), "{accurate}");
}

#[test]
fn the_confirmation_says_the_old_model_goes_when_one_is_on_disk() {
    strings::set_language(Lang::En);
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("translation").join(catalog::LEGACY_TRANSLATION_FILES[0]);
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, vec![0u8; 3 << 20]).unwrap();
    let text = confirm_text(&[&catalog::HY_MT3_LIGHT], dir.path());
    assert!(text.contains("old translation model (3 MB) will be deleted"), "{text}");
}

#[test]
fn a_mac_without_an_apple_chip_is_told_why_and_nothing_is_downloaded() {
    strings::set_language(Lang::En);
    let dir = tempfile::tempdir().unwrap();
    let events = Events::new();
    let mut cfg = config(dir.path(), &events, Source::Generated { key: "k".into() }, 100.0);
    cfg.capacity = Capacity { gpu: Gpu::None, vram: 0 };
    // Nobody answers: the question ends with "no" as soon as the run is stopped.
    let stop = Arc::clone(&cfg.stop);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        stop.store(true, Ordering::SeqCst);
    });
    assert_eq!(run(&cfg), TOutcome::Declined);
    let asked: Vec<_> = events
        .take()
        .into_iter()
        .filter_map(|e| match e {
            SpeechEvent::Ask { question, .. } => Some(question),
            _ => None,
        })
        .collect();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].kind == AskKind::Ok && asked[0].text.contains("not available on this"), "{}", asked[0].text);
    assert!(!cfg.dirs.models.exists());
    // A background run asks nothing.
    cfg.silent = true;
    cfg.stop.store(false, Ordering::SeqCst);
    assert_eq!(run(&cfg), TOutcome::Declined);
    assert!(events.take().iter().all(|e| !matches!(e, SpeechEvent::Ask { .. })));
}

#[test]
fn every_failure_has_a_text() {
    strings::set_language(Lang::En);
    assert!(failure_text(logic::TranslateFail::Server(502)).contains("502"));
    let texts: Vec<_> = [
        logic::TranslateFail::Network,
        logic::TranslateFail::Timeout,
        logic::TranslateFail::Other,
    ]
    .map(failure_text)
    .into();
    assert!(texts.iter().all(|t| !t.starts_with("translation_")));
    assert!(texts[0] != texts[1] && texts[1] != texts[2]);
}

#[test]
fn the_reasons_name_the_chip_or_the_memory() {
    strings::set_language(Lang::En);
    assert!(unavailable_reason_text(Why::NoAppleChip).contains("Apple"));
    let memory = unavailable_reason_text(Why::NeedsMemory { ram_gib: 16 });
    assert!(memory.contains("16"), "{memory}");
}

fn config(
    dir: &std::path::Path,
    events: &Arc<Events>,
    source: Source,
    duration: f64,
) -> Config {
    let media = dir.join("film.mkv");
    std::fs::write(&media, b"x").unwrap();
    Config {
        session: 1,
        silent: false,
        setup_only: false,
        events: Arc::clone(events),
        media,
        duration,
        ffmpeg: "no-ffmpeg".into(),
        dirs: Dirs {
            models: dir.join("models"),
            subtitles: dir.join("subtitles"),
            data: dir.to_path_buf(),
        },
        choice: TranslationChoice::Auto,
        capacity: Capacity { gpu: Gpu::Discrete, vram: 16 * gpu::GIB },
        source,
        source_tag: "t".into(),
        target: "it".into(),
        target_name: "Italian".into(),
        position: Arc::new(AtomicU64::new(0f64.to_bits())),
        stop: Arc::new(AtomicBool::new(false)),
        slot: Arc::new(ServerSlot::default()),
        feed: Arc::new(Feed::default()),
    }
}

/// A run of the translation itself against a fake server on `port`, with no engine to start.
fn on(cfg: &Config, port: u16) -> TOutcome {
    let mut backend = Backend::new(PathBuf::new());
    backend.port = Some(port);
    backend.fixed_port = true;
    translate(cfg, TranslationModel::Light, &mut backend)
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
    assert_eq!(on(&cfg, port), TOutcome::Complete);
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
    // Every progress report is followed by the ranges the entry covers.
    let reported = events.take();
    for (i, event) in reported.iter().enumerate() {
        if let SpeechEvent::Translate(TranslateEvent::Progress { session, .. }) = event {
            assert!(
                matches!(reported.get(i + 1), Some(SpeechEvent::Translate(TranslateEvent::Covered { session: s, .. })) if s == session)
            );
        }
    }
    // A second run finds everything done and asks nothing.
    assert_eq!(on(&cfg, 1), TOutcome::Complete);
    let ranges = events.take().into_iter().find_map(|event| match event {
        SpeechEvent::Translate(TranslateEvent::Covered { session, ranges })
            if session == cfg.session =>
        {
            Some(ranges)
        }
        _ => None,
    });
    assert_eq!(ranges.as_deref(), Some(cache.covered()));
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
    let lookup = |target, source_tag| {
        check_cache(&cfg.dirs, &cfg.media, target, source_tag, cfg.duration)
    };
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
fn a_server_that_keeps_failing_ends_the_translation_after_three_tries() {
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
    let (port, served) = chat_server(3, |_| r#"401 {"error":{"message":"refused"}}"#.into());
    assert_eq!(
        on(&cfg, port),
        TOutcome::Failed(TFail::Service(logic::TranslateFail::Server(401)))
    );
    assert_eq!(served.join().unwrap(), 3);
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
        on(&cfg, port),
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
    assert_eq!(on(&cfg, port), TOutcome::Complete);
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
    assert_eq!(on(&cfg, port), TOutcome::Cancelled);
    served.join().unwrap();
    let key = cache_key_for_file(&cfg.media, 0, &cache_tag("it", "t")).unwrap();
    assert!(
        SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media)
            .cues()
            .is_empty()
    );
}

#[test]
fn a_line_the_model_cannot_give_back_is_kept_but_not_counted_as_done_and_tried_a_couple_of_times()
 {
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
    assert_eq!(on(&cfg, port), TOutcome::UpTo);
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
    assert_eq!(on(&cfg, port), TOutcome::Complete);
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
    let found = runtime::Engine {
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
        ..catalog::LLAMA_SERVER_MACOS_ARM64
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

#[test]
fn a_local_run_without_an_engine_says_so_and_declines() {
    let dir = tempfile::tempdir().unwrap();
    let events = Events::new();
    let cfg = config(
        dir.path(),
        &events,
        Source::Generated { key: "k".into() },
        100.0,
    );
    // Nobody answers: the question ends with "no" as soon as the run is stopped.
    let stop = Arc::clone(&cfg.stop);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        stop.store(true, Ordering::SeqCst);
    });
    // Only meaningful where there is no engine to download (an Intel Mac) and no llama-server is
    // installed; the test machine may have one.
    if catalog::llama_runtime().is_none()
        && !matches!(
            runtime::resolve_runtime_here(&cfg.dirs.models, RuntimeKind::Llama),
            Resolution::Found(_)
        )
    {
        assert_eq!(run(&cfg), TOutcome::Declined);
        let asked: Vec<_> = events
            .take()
            .into_iter()
            .filter_map(|e| match e {
                SpeechEvent::Ask { question, .. } => Some(question),
                _ => None,
            })
            .collect();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].translation && asked[0].kind == AskKind::Ok);
    }
}
