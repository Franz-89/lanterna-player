//! End to end: the translation worker with the real transport and the real chat client, against a
//! mock OpenAI-compatible service started inside the test (no network, no key, no model). Ignored by
//! default; run with `cargo test translate_e2e -- --ignored --nocapture`.
//!
//! The local engine has a smoke test of its own that needs a program and a model:
//!
//! - `LANTERNA_LLAMA_SERVER`: the `llama-server` program (it is started with `--version`);
//! - `LANTERNA_LLAMA_MODEL` (optional): a small GGUF model; with it the program is started with
//!   the arguments of the translation and must become ready and answer a short request.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use lanterna_core::speech::source::TrackSource;
use lanterna_core::speech::{Cue, SubtitleCache, TranslationEngine, cache_key_for_file};

use super::coord::Feed;
use super::form::Form;
use super::procs::ServerSlot;
use super::translate::{self, Config, Source};
use super::{Dirs, Events, SpeechEvent, TOutcome, TranslateEvent};

/// The text a line becomes in the mock: easy to recognise, and tells which line it was.
fn translated(text: &str) -> String {
    format!("IT {text}")
}

/// The numbered lines of the prompt inside a request body, in order.
fn lines_to_translate(body: &str) -> Vec<(usize, String)> {
    let Some(at) = body.find("Lines to translate:") else {
        return Vec::new();
    };
    // The prompt is a JSON string: its line breaks are the two characters `\n`.
    let rest = &body[at + "Lines to translate:".len()..];
    let mut lines = Vec::new();
    for part in rest.split("\\n").skip(1) {
        let Some((number, text)) = part.split_once(". ") else {
            break;
        };
        let Ok(number) = number.parse::<usize>() else {
            break;
        };
        lines.push((number, text.to_string()));
    }
    lines
}

/// What the mock saw.
#[derive(Default)]
struct Seen {
    requests: AtomicUsize,
    with_key: AtomicUsize,
}

/// A chat service on a local port: answers every request with its lines translated, and counts them.
/// It ends when `done` is set.
fn mock_service(done: Arc<AtomicBool>, seen: Arc<Seen>) -> (u16, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        while !done.load(Ordering::SeqCst) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 8192];
            while let Ok(n) = stream.read(&mut buf) {
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).into_owned();
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text[..end]
                        .to_lowercase()
                        .split("content-length: ")
                        .nth(1)
                        .and_then(|l| l.split("\r\n").next())
                        .and_then(|l| l.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if got.len() >= end + 4 + length {
                        break;
                    }
                }
            }
            let request = String::from_utf8_lossy(&got).into_owned();
            seen.requests.fetch_add(1, Ordering::SeqCst);
            if request
                .to_lowercase()
                .contains("authorization: bearer test-key")
            {
                seen.with_key.fetch_add(1, Ordering::SeqCst);
            }
            let answer: String = lines_to_translate(&request)
                .iter()
                .map(|(n, text)| format!("{n}. {}\\n", translated(text)))
                .collect();
            let body = format!(r#"{{"choices":[{{"message":{{"content":"{answer}"}}}}]}}"#);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
        }
    });
    (port, handle)
}

fn config(dir: &std::path::Path, events: &Arc<Events>, source: Source, port: u16) -> Config {
    let media = dir.join("film.mkv");
    // Written once: the cache entry depends on the file's modification time.
    if !media.exists() {
        std::fs::write(&media, b"x").unwrap();
    }
    Config {
        session: 1,
        events: Arc::clone(events),
        media,
        duration: 120.0,
        ffmpeg: "no-ffmpeg".into(),
        dirs: Dirs {
            models: dir.join("models"),
            subtitles: dir.join("subtitles"),
            data: dir.to_path_buf(),
        },
        engine: TranslationEngine::Online,
        online: Some(Form {
            service: "other".into(),
            address: format!("http://127.0.0.1:{port}/v1"),
            model: "m".into(),
            key: "test-key".into(),
        }),
        key_from_keyring: false,
        ask_about: None,
        source,
        source_tag: "e2e".into(),
        target: "it".into(),
        target_name: "Italian".into(),
        position: Arc::new(AtomicU64::new(0f64.to_bits())),
        stop: Arc::new(AtomicBool::new(false)),
        slot: Arc::new(ServerSlot::default()),
        feed: Arc::new(Feed::default()),
    }
}

/// Everything the events said until the run finished (or the limit passed). Questions are answered
/// "yes". Returns the events and how long the run took.
fn run_to_end(
    cfg: Config,
    events: &Arc<Events>,
    limit: Duration,
) -> (Vec<TranslateEvent>, Duration) {
    let began = Instant::now();
    translate::spawn(cfg).unwrap();
    let mut seen = Vec::new();
    while began.elapsed() < limit {
        for event in events.take() {
            match event {
                SpeechEvent::Ask { question, .. } => question.answer(true),
                SpeechEvent::Translate(event) => seen.push(event),
                _ => {}
            }
        }
        if seen
            .iter()
            .any(|e| matches!(e, TranslateEvent::Finished { .. }))
        {
            return (seen, began.elapsed());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the translation did not finish in {limit:?}: {seen:?}");
}

fn finished(seen: &[TranslateEvent]) -> TOutcome {
    seen.iter()
        .find_map(|e| match e {
            TranslateEvent::Finished { outcome, .. } => Some(*outcome),
            _ => None,
        })
        .expect("a Finished event")
}

/// The lines of the translation of `media` (tag `e2e`, into Italian) that are in the cache.
fn cached_texts(subtitles: &std::path::Path, media: &std::path::Path) -> Vec<String> {
    let key = cache_key_for_file(media, 0, &translate::cache_tag("it", "e2e")).unwrap();
    SubtitleCache::open(subtitles, &key, media)
        .cues()
        .iter()
        .map(|c| c.text.clone())
        .collect()
}

#[test]
#[ignore = "end to end against a mock service: see the module documentation"]
fn translates_an_srt_over_http_asks_once_and_reports_the_track() {
    let dir = tempfile::tempdir().unwrap();
    let mut srt = String::new();
    // Twenty-five lines: three batches of at most ten, over the length of the file.
    for i in 0..25 {
        let (s, e) = (2 + i * 4, 4 + i * 4);
        srt.push_str(&format!(
            "{}\n00:{:02}:{:02},000 --> 00:{:02}:{:02},000\nLine {i}\n\n",
            i + 1,
            s / 60,
            s % 60,
            e / 60,
            e % 60
        ));
    }
    let path: PathBuf = dir.path().join("a.srt");
    std::fs::write(&path, srt).unwrap();
    let (done, seen) = (Arc::new(AtomicBool::new(false)), Arc::new(Seen::default()));
    let (port, server) = mock_service(Arc::clone(&done), Arc::clone(&seen));
    let events = Events::new();
    let mut cfg = config(
        dir.path(),
        &events,
        Source::Track(TrackSource::Srt(path)),
        port,
    );
    // A service that is not on this computer is asked about first; this one is on loopback by
    // address, so the notice is forced here to see the whole flow.
    cfg.ask_about = Some("Mock".into());
    let (subtitles, media) = (cfg.dirs.subtitles.clone(), cfg.media.clone());
    let (got, took) = run_to_end(cfg, &events, Duration::from_secs(60));
    assert_eq!(finished(&got), TOutcome::Complete);
    assert!(
        got.iter().any(|e| matches!(
            e,
            TranslateEvent::NoticeAccepted { notice, .. } if *notice == format!("other@http://127.0.0.1:{port}/v1")
        )),
        "{got:?}"
    );
    assert!(
        got.iter()
            .any(|e| matches!(e, TranslateEvent::Track { .. })),
        "the translated track was announced"
    );
    assert!(
        got.iter()
            .any(|e| matches!(e, TranslateEvent::Progress { percent: 100, .. }))
    );
    let texts = cached_texts(&subtitles, &media);
    assert_eq!(texts.len(), 25);
    assert_eq!(texts[0], "IT Line 0");
    assert_eq!(texts[24], "IT Line 24");
    let requests = seen.requests.load(Ordering::SeqCst);
    assert!(requests >= 3, "{requests} requests");
    assert_eq!(
        seen.with_key.load(Ordering::SeqCst),
        requests,
        "every request carried the key"
    );
    println!("e2e online: 25 lines in {requests} requests, {took:.2?}");
    // Again: everything is cached, nothing is asked.
    let before = seen.requests.load(Ordering::SeqCst);
    let again = config(
        dir.path(),
        &events,
        Source::Track(TrackSource::Srt(dir.path().join("a.srt"))),
        port,
    );
    let (got, took) = run_to_end(again, &events, Duration::from_secs(30));
    assert_eq!(finished(&got), TOutcome::Complete);
    assert_eq!(seen.requests.load(Ordering::SeqCst), before);
    println!("e2e online: second run from the cache in {took:.2?}");
    done.store(true, Ordering::SeqCst);
    server.join().unwrap();
}

#[test]
#[ignore = "end to end against a mock service: see the module documentation"]
fn follows_generated_subtitles_that_grow_and_stops_promptly_when_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let (done, seen) = (Arc::new(AtomicBool::new(false)), Arc::new(Seen::default()));
    let (port, server) = mock_service(Arc::clone(&done), Arc::clone(&seen));
    let events = Events::new();
    let cfg = config(
        dir.path(),
        &events,
        Source::Generated { key: "gen".into() },
        port,
    );
    std::fs::create_dir_all(&cfg.dirs.subtitles).unwrap();
    let mut generated = SubtitleCache::open(&cfg.dirs.subtitles, "gen", &cfg.media);
    generated
        .add_chunk(
            (0.0, 60.0),
            vec![Cue::new(1.0, 2.0, "Hello"), Cue::new(50.0, 51.0, "Bye")],
        )
        .unwrap();
    // The generation is running: its entry is the one in the feed, and it adds the rest later.
    let feed = Arc::clone(&cfg.feed);
    let run = feed.started();
    feed.entry(run, "gen");
    let (subtitles, media) = (cfg.dirs.subtitles.clone(), cfg.media.clone());
    let more = {
        let feed = Arc::clone(&feed);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(700));
            let mut generated = SubtitleCache::open(&subtitles, "gen", &media);
            generated
                .add_chunk((60.0, 120.0), vec![Cue::new(70.0, 71.0, "Again")])
                .unwrap();
            generated.mark_complete().unwrap();
            feed.grew();
            feed.ended(run);
        })
    };
    let probe_dirs = (cfg.dirs.subtitles.clone(), cfg.media.clone());
    let probe_key =
        cache_key_for_file(&probe_dirs.1, 0, &translate::cache_tag("it", "e2e")).unwrap();
    let (got, took) = run_to_end(cfg, &events, Duration::from_secs(60));
    more.join().unwrap();
    assert_eq!(finished(&got), TOutcome::Complete, "{got:?}");
    let cache = SubtitleCache::open(&probe_dirs.0, &probe_key, &probe_dirs.1);
    let texts: Vec<_> = cache.cues().iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts, ["IT Hello", "IT Bye", "IT Again"]);
    println!("e2e online: followed the growing generation in {took:.2?}");

    // A run that waits for more text ends within a moment of being cancelled.
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(
        dir.path(),
        &events,
        Source::Generated { key: "gen".into() },
        port,
    );
    std::fs::create_dir_all(&cfg.dirs.subtitles).unwrap();
    SubtitleCache::open(&cfg.dirs.subtitles, "gen", &cfg.media)
        .add_chunk((0.0, 60.0), vec![Cue::new(1.0, 2.0, "Hello")])
        .unwrap();
    let feed = Arc::clone(&cfg.feed);
    let run = feed.started();
    feed.entry(run, "gen");
    let stop = Arc::clone(&cfg.stop);
    let waiting = Arc::clone(&events);
    translate::spawn(cfg).unwrap();
    std::thread::sleep(Duration::from_millis(800));
    let cancelled_at = Instant::now();
    stop.store(true, Ordering::SeqCst);
    let mut outcome = None;
    while cancelled_at.elapsed() < Duration::from_secs(5) && outcome.is_none() {
        for event in waiting.take() {
            if let SpeechEvent::Translate(TranslateEvent::Finished { outcome: o, .. }) = event {
                outcome = Some(o);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(outcome, Some(TOutcome::Cancelled));
    println!("e2e online: cancelled in {:.2?}", cancelled_at.elapsed());
    assert!(cancelled_at.elapsed() < Duration::from_secs(2));
    done.store(true, Ordering::SeqCst);
    server.join().unwrap();
}

#[test]
#[ignore = "needs LANTERNA_LLAMA_SERVER (and LANTERNA_LLAMA_MODEL for the full check): see the module documentation"]
fn the_local_engine_starts_and_answers() {
    use lanterna_core::speech::whisper::wait_ready;
    use lanterna_core::speech::{ChatClient, LocalHttp};

    let Some(exe) = std::env::var_os("LANTERNA_LLAMA_SERVER").map(PathBuf::from) else {
        println!("skipped: LANTERNA_LLAMA_SERVER is not set");
        return;
    };
    let version = std::process::Command::new(&exe)
        .arg("--version")
        .output()
        .expect("the program runs");
    assert!(version.status.success(), "{version:?}");
    let Some(model) = std::env::var_os("LANTERNA_LLAMA_MODEL").map(PathBuf::from) else {
        println!(
            "llama-server runs ({} bytes of version text); no model: not started",
            version.stderr.len() + version.stdout.len()
        );
        return;
    };
    let port = super::procs::free_port().unwrap();
    let slot = ServerSlot::default();
    let began = Instant::now();
    slot.set(
        super::procs::Server::start(&exe, &super::logic::llama_args(&model, port), None).unwrap(),
    );
    let ready = loop {
        match wait_ready(port, Duration::from_millis(500)) {
            Ok(()) => break true,
            Err(_) if slot.exited() || began.elapsed() > Duration::from_secs(240) => break false,
            Err(_) => {}
        }
    };
    assert!(ready, "llama-server did not become ready");
    println!("llama-server ready in {:.1?}", began.elapsed());
    let mut client = ChatClient::new(
        Arc::new(LocalHttp),
        &format!("http://127.0.0.1:{port}"),
        "gemma",
    );
    client.timeout = Duration::from_secs(120);
    let answer = client
        .complete("Reply with the single word: OK", 8)
        .unwrap();
    assert!(!answer.trim().is_empty());
    slot.kill();
}
