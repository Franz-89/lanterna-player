use super::*;
use crate::i18n::Lang;
use lanterna_core::speech::{SubtitleCache, cache_key_for_file};
use std::time::Instant;

#[test]
fn the_confirmation_lists_the_parts_the_total_and_the_folder() {
    i18n::set_language(Lang::En);
    let text = confirm_text(
        &[&catalog::WHISPER_RUNTIME, &catalog::WHISPER_TURBO],
        Path::new("/home/x/.local/share/Lanterna/models"),
    );
    assert!(text.contains("20 MB") && text.contains("574 MB"), "{text}");
    assert!(
        text.contains("594 MB"),
        "the total is the sum of the sizes: {text}"
    );
    assert!(
        text.contains("/home/x/.local/share/Lanterna/models"),
        "{text}"
    );
    let fast = confirm_text(&[&catalog::WHISPER_SMALL], Path::new("/m"));
    assert!(fast.contains("190 MB") && !fast.contains("574"), "{fast}");
    assert_ne!(
        confirm_text(&[&catalog::WHISPER_TURBO], Path::new("m")),
        confirm_text(&[&catalog::WHISPER_SMALL], Path::new("m")),
        "the model is named by its kind"
    );
}

/// A stand-in for whisper-server in `dir`: it notes each start in `calls`, quits at once when
/// started for the graphics card (no `-ng`), or always when `always_quits`; otherwise it writes
/// its port to `port` and waits, and the test answers the readiness check on that port. The
/// file is written by another process: an executable this process had open for writing could
/// be inherited by a child forked meanwhile and then refuse to run ("text file busy").
fn stub_server(dir: &Path, always_quits: bool) -> PathBuf {
    let exe = dir.join("whisper-server");
    let quit = if always_quits { "exit 1" } else { ":" };
    let script = format!(
        "#!/bin/sh\n\
             echo \"$*\" >> calls\n\
             {quit}\n\
             case \" $* \" in *\" -ng \"*) ;; *) exit 1 ;; esac\n\
             while [ $# -gt 0 ]; do\n\
             [ \"$1\" = --port ] && echo \"$2\" > port.tmp && mv port.tmp port\n\
             shift\n\
             done\n\
             exec sleep 60\n"
    );
    let status = std::process::Command::new("sh")
        .args([
            "-c",
            "printf '%s' \"$1\" > \"$2\" && chmod 755 \"$2\"",
            "sh",
        ])
        .arg(&script)
        .arg(&exe)
        .status()
        .unwrap();
    assert!(status.success());
    exe
}

/// Answers every `/health` with 200 on the port the stand-in writes, once it writes one, until
/// `done` is set (or a deadline passes, so a test that never asks does not hang). Returns the
/// port it served.
fn answer_health(dir: PathBuf, done: Arc<AtomicBool>) -> std::thread::JoinHandle<Option<u16>> {
    use std::io::{Read, Write};
    std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(60);
        let over = || done.load(Ordering::SeqCst) || Instant::now() >= deadline;
        let port: u16 = loop {
            if let Some(p) = std::fs::read_to_string(dir.join("port"))
                .ok()
                .and_then(|s| s.trim().parse().ok())
            {
                break p;
            }
            if over() {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let listener = std::net::TcpListener::bind(("127.0.0.1", port)).ok()?;
        listener.set_nonblocking(true).ok()?;
        while !over() {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut request = [0u8; 1024];
                    let _ = stream.read(&mut request);
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    );
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        Some(port)
    })
}

fn server_config(dir: &Path) -> Config {
    Config {
        session: 1,
        events: Events::new(),
        media: dir.join("film.mkv"),
        duration: 60.0,
        audio_index: 0,
        ffmpeg: dir.join("ffmpeg"),
        dirs: Dirs {
            models: dir.join("models"),
            subtitles: dir.join("subtitles"),
            data: dir.join("data"),
        },
        choice: lanterna_core::speech::ModelChoice::Fast,
        turbo_rtf: None,
        language: None,
        position: Arc::new(AtomicU64::new(0)),
        stop: Arc::new(AtomicBool::new(false)),
        slot: Arc::new(ServerSlot::default()),
        save_next_to_video: true,
        feed: Arc::new(Feed::default()),
        feed_run: 1,
    }
}

fn calls(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("calls"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn has_ng(call: &str) -> bool {
    call.split_whitespace().any(|a| a == "-ng")
}

#[test]
fn a_server_that_quits_on_the_graphics_card_is_started_again_for_the_processor() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine {
        exe: stub_server(dir.path(), false),
        gpu: true,
    };
    let cfg = server_config(dir.path());
    let done = Arc::new(AtomicBool::new(false));
    let answered = answer_health(dir.path().to_path_buf(), done.clone());
    let started = start_server(&cfg, &engine, WhisperModel::Small, Gpu::Integrated);
    done.store(true, Ordering::SeqCst);
    let served = answered.join().unwrap();
    let calls = calls(dir.path());
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(
        !has_ng(&calls[0]),
        "first start asks for the card: {calls:?}"
    );
    assert!(
        has_ng(&calls[1]),
        "the retry is for the processor: {calls:?}"
    );
    assert_eq!(
        started.ok(),
        served,
        "the run goes on with the second server"
    );
    assert!(cfg.slot.is_running() && !cfg.slot.exited());
    cfg.slot.kill();
}

#[test]
fn a_server_that_quits_on_the_processor_is_not_started_again() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine {
        exe: stub_server(dir.path(), true),
        gpu: true,
    };
    // Already on the processor: one start, and its failure is the run's.
    let cfg = server_config(dir.path());
    let started = start_server(&cfg, &engine, WhisperModel::Small, Gpu::None);
    assert_eq!(started, Err(StartFailure::Failed));
    let first = calls(dir.path());
    assert!(matches!(first.as_slice(), [c] if has_ng(c)), "{first:?}");
    // On the card: the retry on the processor fails too, and there is no third start.
    std::fs::remove_file(dir.path().join("calls")).unwrap();
    let started = start_server(&cfg, &engine, WhisperModel::Small, Gpu::Discrete);
    assert_eq!(started, Err(StartFailure::Failed));
    let both = calls(dir.path());
    assert_eq!(both.len(), 2, "{both:?}");
    assert!(!has_ng(&both[0]) && has_ng(&both[1]), "{both:?}");
}

#[test]
fn after_a_failed_request_every_later_server_starts_on_the_processor() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine {
        exe: stub_server(dir.path(), false),
        gpu: true,
    };
    let cfg = server_config(dir.path());
    let mut runtime = Runtime {
        cfg: &cfg,
        engine: &engine,
        model: WhisperModel::Small,
        gpu: Gpu::Discrete,
        cpu_only: false,
    };
    runtime.fallback_to_cpu();
    let done = Arc::new(AtomicBool::new(false));
    let answered = answer_health(dir.path().to_path_buf(), done.clone());
    let started = runtime.start_server();
    done.store(true, Ordering::SeqCst);
    let served = answered.join().unwrap();
    let calls = calls(dir.path());
    assert!(matches!(calls.as_slice(), [c] if has_ng(c)), "{calls:?}");
    assert_eq!(started.ok(), served);
    cfg.slot.kill();
}

#[test]
fn a_stopped_handle_kills_the_server_slot() {
    let handle = Handle::new();
    assert!(!handle.stop.load(Ordering::SeqCst));
    handle.cancel();
    assert!(handle.stop.load(Ordering::SeqCst) && !handle.slot.is_running());
}

#[test]
fn every_lookup_answers_and_only_a_filled_cache_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("film.mkv");
    std::fs::write(&media, b"x").unwrap();
    let dirs = Dirs {
        models: dir.path().join("models"),
        subtitles: dir.path().join("subtitles"),
        data: dir.path().to_path_buf(),
    };
    let events = Events::new();
    let missed = |found: &[SpeechEvent]| {
        matches!(
            found,
            [SpeechEvent::Cached {
                srt: None,
                language: None,
                file: 7,
                ..
            }]
        )
    };
    // No folder yet: the answer says there is nothing.
    check_cache(&events, &dirs, &media, "film.mkv", 7, 0, None);
    let found = events.take();
    assert!(missed(&found), "{found:?}");

    let key = cache_key_for_file(&media, 0, "auto").unwrap();
    std::fs::create_dir_all(&dirs.subtitles).unwrap();
    let mut cache = SubtitleCache::open(&dirs.subtitles, &key, &media);
    cache.lock_language("it");
    cache.set_model("m");
    cache
        .add_chunk(
            (0.0, 30.0),
            vec![lanterna_core::speech::Cue::new(1.0, 2.0, "Ciao")],
        )
        .unwrap();
    check_cache(&events, &dirs, &media, "film.mkv", 7, 0, None);
    let found = events.take();
    assert!(
        matches!(found.as_slice(), [SpeechEvent::Cached { srt: Some(_), language: Some(l), file: 7, .. }] if l == "it"),
        "{found:?}"
    );
    // Another audio track or a forced language is another entry.
    check_cache(&events, &dirs, &media, "film.mkv", 7, 1, None);
    let found = events.take();
    assert!(missed(&found), "{found:?}");
    check_cache(&events, &dirs, &media, "film.mkv", 7, 0, Some("en"));
    let found = events.take();
    assert!(missed(&found), "{found:?}");
}
