//! One run of "generate subtitles" on its own thread: choose the model, ask and download what is
//! missing, start whisper-server, then keep recognizing chunks ahead of the playback position.
//! Everything it tells the window goes through [`SpeechEvent`]s; it never touches mpv.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use lanterna_core::speech::catalog::{self, Component, WhisperModel};
use lanterna_core::speech::planner::{self, PlanRequest};
use lanterna_core::speech::whisper::{transcribe, wait_ready};
use lanterna_core::speech::{SpeechError, SubtitleCache, cache_key_for_file};

use super::coord::{Claim, Feed};
use super::engine::{self, Engine, Resolution};
use super::logic::{self, Gpu, IDLE_STOP_SECS};
use super::models::Placement;
use super::procs::{ExtractError, Server, ServerSlot, extract_chunk, free_port};
use super::{Dirs, Events, Fail, Outcome, Phase, SpeechEvent, ask_unless_stopped, gpu, install};
use crate::strings::{self, Key};

/// What a run needs; all of it is decided on the UI thread.
pub struct Config {
    pub session: u64,
    /// Where the run reports, and asks the confirmation of the download.
    pub events: Arc<Events>,
    pub media: PathBuf,
    pub duration: f64,
    /// Index among the file's own audio streams.
    pub audio_index: u32,
    pub ffmpeg: PathBuf,
    pub dirs: Dirs,
    pub choice: lanterna_core::speech::ModelChoice,
    pub turbo_rtf: Option<f64>,
    /// ISO 639-1 code the user fixed, or `None` to detect.
    pub language: Option<String>,
    /// The playback position, as `f64` bits, kept up to date by the window.
    pub position: Arc<AtomicU64>,
    pub stop: Arc<AtomicBool>,
    pub slot: Arc<ServerSlot>,
    /// Tells the translations that follow the text when it grows; `run` is this run's number in it.
    pub feed: Arc<Feed>,
    pub feed_run: u64,
}

/// The pieces of a run that a window thread keeps to stop it.
#[derive(Clone)]
pub struct Handle {
    pub stop: Arc<AtomicBool>,
    pub slot: Arc<ServerSlot>,
}

impl Handle {
    pub fn new() -> Handle {
        Handle {
            stop: Arc::new(AtomicBool::new(false)),
            slot: Arc::new(ServerSlot::default()),
        }
    }

    /// Stops the run: the thread ends at its next look at the flag, and the request it is waiting
    /// for fails at once because the server is gone.
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.slot.kill();
    }
}

/// Starts the thread of a run. The thread starts the server, so it must outlive it: the server is
/// stopped here before the thread ends (the kernel kills a child whose parent thread exits).
pub fn spawn(cfg: Config) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("lanterna-speech".into())
        .spawn(move || {
            let outcome = run_to_end(&cfg);
            cfg.events.push(SpeechEvent::Finished {
                session: cfg.session,
                outcome,
            });
        })?;
    Ok(())
}

/// Runs everything of a run on the calling thread, then stops the server and tells the feed that
/// the generation is over.
pub fn run_to_end(cfg: &Config) -> Outcome {
    let outcome = run(cfg);
    cfg.slot.kill();
    cfg.feed.ended(cfg.feed_run);
    log::info!("speech: run {} ended: {outcome:?}", cfg.session);
    outcome
}

fn send(cfg: &Config, event: SpeechEvent) {
    cfg.events.push(event);
}

fn stopped(cfg: &Config) -> bool {
    cfg.stop.load(Ordering::SeqCst)
}

/// What the confirmation dialog says: the parts, the total and the folder.
pub fn confirm_text(components: &[&Component], folder: &Path) -> String {
    let items: Vec<String> = components
        .iter()
        .map(|c| {
            let name = match (c.kind, c.id == catalog::WHISPER_TURBO.id) {
                (catalog::ComponentKind::Engine, _) => Key::SpeechComponentEngine,
                (_, true) => Key::SpeechComponentModelAccurate,
                _ => Key::SpeechComponentModelFast,
            };
            strings::text_with(
                Key::SpeechDownloadItem,
                &[
                    ("name", strings::text(name)),
                    ("size", &logic::megabytes(c.size).to_string()),
                ],
            )
        })
        .collect();
    let total = logic::megabytes(logic::total_bytes(components)).to_string();
    strings::text_with(
        Key::SpeechConfirmDownload,
        &[
            ("items", &items.join("\n")),
            ("total", &total),
            ("folder", &folder.to_string_lossy()),
        ],
    )
}

fn run(cfg: &Config) -> Outcome {
    send(
        cfg,
        SpeechEvent::Phase {
            session: cfg.session,
            phase: Phase::Preparing,
        },
    );
    if !cfg.ffmpeg.is_file() {
        return Outcome::Failed(Fail::MissingFfmpeg);
    }
    let (found, download) = match engine::resolve_here(&cfg.dirs.models) {
        Resolution::Found(engine) => (Some(engine), None),
        Resolution::Download(component) => (None, Some(component)),
        Resolution::Unavailable => return Outcome::Failed(Fail::Unavailable),
    };
    // An engine that cannot use the graphics card works as if there were none.
    let gpu = if found.as_ref().is_none_or(|e| e.gpu) {
        gpu::detect()
    } else {
        Gpu::None
    };
    let model = logic::pick_model(cfg.choice, gpu, cfg.turbo_rtf);
    log::info!(
        "speech: model {model:?} (choice {:?}, card {gpu:?}, turbo speed {})",
        cfg.choice,
        cfg.turbo_rtf
            .map_or_else(|| "not measured".to_string(), |r| format!("{r:.1}x"))
    );
    let missing = logic::missing_components(&cfg.dirs.models, download, model);
    if !missing.is_empty() {
        if missing.iter().any(|c| !c.is_pinned()) {
            return Outcome::Failed(Fail::Unavailable);
        }
        let text = confirm_text(&missing, &cfg.dirs.models);
        let agreed = ask_unless_stopped(&cfg.events, cfg.session, text, &cfg.stop);
        if stopped(cfg) {
            return Outcome::Cancelled;
        }
        if !agreed {
            return Outcome::Declined;
        }
        let mut phase = None;
        let downloaded =
            install::download_all(&missing, &cfg.dirs.models, &cfg.stop, |part, percent| {
                if phase != Some(part) {
                    phase = Some(part);
                    send(
                        cfg,
                        SpeechEvent::Phase {
                            session: cfg.session,
                            phase: Phase::Downloading(part),
                        },
                    );
                }
                send(
                    cfg,
                    SpeechEvent::Progress {
                        session: cfg.session,
                        percent,
                    },
                );
            });
        if let Err(outcome) = downloaded {
            return outcome;
        }
    }
    if stopped(cfg) {
        return Outcome::Cancelled;
    }
    // What was just downloaded is the engine of this run (its folder is where the program is).
    let engine = found.unwrap_or_else(|| Engine {
        exe: download
            .map(|c| c.main_file(&cfg.dirs.models))
            .unwrap_or_default(),
        gpu: true,
    });
    generate(cfg, &engine, model, gpu)
}

/// Starts whisper-server and waits until the model is loaded.
fn start_server(
    cfg: &Config,
    engine: &Engine,
    model: WhisperModel,
    gpu: Gpu,
) -> Result<u16, Outcome> {
    match start_server_once(cfg, engine, model, gpu == Gpu::None) {
        // A server that was asked for the graphics card and quit before it was ready (the driver
        // listed a device but could not make a logical one, say) is started once more for the
        // processor.
        Err((_, true)) if gpu != Gpu::None && !stopped(cfg) => {
            log::warn!(
                "speech: whisper-server quit with the graphics card, retrying on the processor"
            );
            start_server_once(cfg, engine, model, true).map_err(|(outcome, _)| outcome)
        }
        other => other.map_err(|(outcome, _)| outcome),
    }
}

/// One start of the server. The error says whether the program quit before it was ready.
fn start_server_once(
    cfg: &Config,
    engine: &Engine,
    model: WhisperModel,
    no_gpu: bool,
) -> Result<u16, (Outcome, bool)> {
    let exe = &engine.exe;
    let model_file = model.component().main_file(&cfg.dirs.models);
    let port = free_port().map_err(|_| (Outcome::Failed(Fail::Engine), false))?;
    let threads = logic::thread_count(std::thread::available_parallelism().map_or(4, usize::from));
    let args = logic::server_args(&model_file, port, threads, no_gpu);
    // The recognition runs on the card the hardware reading chose, never on another one a laptop
    // may also have; with no card (or an engine without one) the variable is cleared.
    let placement = if no_gpu {
        Placement::Cpu
    } else {
        Placement::Gpu
    };
    let envs = logic::server_env(&gpu::hardware().gpu, placement);
    let _ = std::fs::create_dir_all(&cfg.dirs.data);
    let log = std::fs::File::create(cfg.dirs.data.join("whisper-server.log")).ok();
    let server = Server::start(exe, &args, &envs, log).map_err(|e| {
        log::warn!("speech: cannot start {}: {e}", exe.display());
        (Outcome::Failed(Fail::Engine), false)
    })?;
    cfg.slot.set(server);
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        if stopped(cfg) {
            return Err((Outcome::Cancelled, false));
        }
        match wait_ready(port, Duration::from_millis(500)) {
            Ok(()) => return Ok(port),
            Err(_) if cfg.slot.exited() || Instant::now() >= deadline => {
                log::warn!("speech: whisper-server did not become ready");
                let exited = cfg.slot.exited();
                return Err(if stopped(cfg) {
                    (Outcome::Cancelled, false)
                } else {
                    (Outcome::Failed(Fail::Engine), exited)
                });
            }
            Err(_) => {}
        }
    }
}

/// Sleeps `total`, waking early when the run is stopped.
fn nap(cfg: &Config, total: Duration) {
    let until = Instant::now() + total;
    while Instant::now() < until && !stopped(cfg) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn generate(cfg: &Config, engine: &Engine, model: WhisperModel, gpu: Gpu) -> Outcome {
    let tag = logic::spoken_tag(cfg.language.as_deref());
    let key = match cache_key_for_file(&cfg.media, i64::from(cfg.audio_index), &tag) {
        Ok(key) => key,
        Err(e) => {
            log::warn!("speech: no cache key for {}: {e}", cfg.media.display());
            return Outcome::Failed(Fail::Unknown);
        }
    };
    if let Err(e) = std::fs::create_dir_all(&cfg.dirs.subtitles) {
        log::warn!(
            "speech: cannot create {}: {e}",
            cfg.dirs.subtitles.display()
        );
        return Outcome::Failed(Fail::Disk);
    }
    // From here on this run is the only writer of the entry (a run that was stopped can no longer write).
    let claim = Claim::new(&key);
    cfg.feed.entry(cfg.feed_run, &key);
    let mut cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
    let duration = cfg.duration;
    send(
        cfg,
        SpeechEvent::Phase {
            session: cfg.session,
            phase: Phase::Generating,
        },
    );
    send(
        cfg,
        SpeechEvent::Progress {
            session: cfg.session,
            percent: logic::coverage_percent(cache.covered(), duration),
        },
    );
    if !cache.cues().is_empty() {
        send(
            cfg,
            SpeechEvent::Track {
                session: cfg.session,
                srt: cache.srt_path().to_path_buf(),
                language: cache.language().map(str::to_string),
            },
        );
    }
    let model_name = model.component().id;
    let mut port: Option<u16> = None;
    let mut idle_since: Option<Instant> = None;
    let mut failures = 0u32;
    let mut chunks = 0u32;
    let mut last_percent = logic::coverage_percent(cache.covered(), duration);
    loop {
        if stopped(cfg) {
            return Outcome::Cancelled;
        }
        let position = f64::from_bits(cfg.position.load(Ordering::SeqCst));
        // Ahead of the playback first; once that is covered, the rest of the file, so the cache ends complete.
        let request = PlanRequest::new(position, duration, cache.covered());
        let Some((start, end)) = planner::next_chunk(&request) else {
            if cache.is_complete(duration) {
                match claim.write(&cfg.stop, || cache.mark_complete()) {
                    None => return Outcome::Cancelled,
                    Some(Err(e)) => log::warn!("speech: cannot mark the subtitles complete: {e}"),
                    Some(Ok(())) => cfg.feed.grew(),
                }
                send(
                    cfg,
                    SpeechEvent::Progress {
                        session: cfg.session,
                        percent: 100,
                    },
                );
                return Outcome::Complete;
            }
            // The window ahead is done: wait for the position to move, and let the server go after a minute.
            if idle_since.is_none() {
                send(
                    cfg,
                    SpeechEvent::Phase {
                        session: cfg.session,
                        phase: Phase::Waiting,
                    },
                );
            }
            let since = *idle_since.get_or_insert_with(Instant::now);
            if port.is_some() && since.elapsed() >= Duration::from_secs(IDLE_STOP_SECS) {
                log::info!("speech: idle, stopping whisper-server");
                cfg.slot.kill();
                port = None;
            }
            nap(cfg, Duration::from_millis(250));
            continue;
        };
        if idle_since.take().is_some() {
            send(
                cfg,
                SpeechEvent::Phase {
                    session: cfg.session,
                    phase: Phase::Generating,
                },
            );
        }
        let server_port = match port {
            Some(p) => p,
            None => match start_server(cfg, engine, model, gpu) {
                Ok(p) => *port.insert(p),
                Err(outcome) => return outcome,
            },
        };
        let wav = match extract_chunk(
            &cfg.ffmpeg,
            &cfg.media,
            start,
            end - start,
            cfg.audio_index,
            &cfg.stop,
            Duration::from_secs(120),
        ) {
            Ok(wav) => wav,
            Err(ExtractError::Stopped) => return Outcome::Cancelled,
            Err(ExtractError::Failed(why)) => {
                log::warn!("speech: {why}");
                return Outcome::Failed(Fail::Unknown);
            }
            // Nothing to hear here: it counts as done, so that the planner moves on.
            Err(ExtractError::Empty) => {
                match claim.write(&cfg.stop, || cache.add_chunk((start, end), Vec::new())) {
                    None => return Outcome::Cancelled,
                    Some(Err(e)) => {
                        log::warn!("speech: cannot save the subtitles: {e}");
                        return Outcome::Failed(Fail::Disk);
                    }
                    Some(Ok(())) => cfg.feed.grew(),
                }
                continue;
            }
        };
        // Whisper detects the language until the user chose one or enough chunks agreed on it.
        let language = cfg
            .language
            .as_deref()
            .or(cache.locked_language())
            .map(str::to_string);
        let began = Instant::now();
        let transcript = match transcribe(
            server_port,
            &wav,
            language.as_deref(),
            Duration::from_secs(300),
        ) {
            Ok(t) => t,
            Err(_) if stopped(cfg) => return Outcome::Cancelled,
            Err(e) => {
                failures += 1;
                log::warn!("speech: recognition failed ({failures}): {}", describe(&e));
                if failures >= 2 {
                    return Outcome::Failed(Fail::Engine);
                }
                // Start the server again for the second try.
                cfg.slot.kill();
                port = None;
                continue;
            }
        };
        failures = 0;
        chunks += 1;
        let took = began.elapsed().as_secs_f64();
        if chunks == 2
            && model == WhisperModel::Turbo
            && let Some(rtf) = logic::realtime_factor(end - start, took)
        {
            send(
                cfg,
                SpeechEvent::Measured {
                    session: cfg.session,
                    rtf,
                },
            );
        }
        log::debug!(
            "speech: {start:.1}-{end:.1} s in {took:.2} s, {} lines",
            transcript.segments.len()
        );
        // A language counts only when whisper was sure and there was speech to judge it by, and it is
        // fixed only when several chunks agree: one chunk of a name and noise must not decide the film.
        let detected = transcript.confident_language().map(str::to_string);
        let cues = planner::clip_to_chunk(transcript.segments, start, end);
        let had_lines = !cues.is_empty();
        cache.set_model(model_name);
        match (cfg.language.as_deref(), language) {
            (Some(chosen), _) => cache.lock_language(chosen),
            (None, None) => {
                let redo = cache.note_heard((start, end), detected.as_deref(), had_lines);
                if let Some(settled) = cache.locked_language() {
                    log::info!(
                        "speech: language settled as {settled}; {} chunk(s) heard otherwise are done again",
                        redo.len()
                    );
                }
            }
            (None, Some(_)) => {}
        }
        match claim.write(&cfg.stop, || cache.add_chunk((start, end), cues)) {
            None => return Outcome::Cancelled,
            Some(Err(e)) => {
                log::warn!("speech: cannot save the subtitles: {e}");
                return Outcome::Failed(Fail::Disk);
            }
            Some(Ok(())) => cfg.feed.grew(),
        }
        let percent = logic::coverage_percent(cache.covered(), duration);
        if percent != last_percent {
            last_percent = percent;
            send(
                cfg,
                SpeechEvent::Progress {
                    session: cfg.session,
                    percent,
                },
            );
        }
        if had_lines {
            send(
                cfg,
                SpeechEvent::Track {
                    session: cfg.session,
                    srt: cache.srt_path().to_path_buf(),
                    language: cache.language().map(str::to_string),
                },
            );
        }
    }
}

fn describe(e: &SpeechError) -> String {
    e.to_string()
}

/// Looks for generated subtitles of a file that was just opened and tells the window about them.
/// Only runs when the folder of the cache exists, i.e. the feature has been used.
pub fn check_cache(
    events: &Events,
    dirs: &Dirs,
    media: &Path,
    path: &str,
    file: u64,
    audio_index: u32,
    language: Option<&str>,
) {
    // The folder only exists once the feature was used; this runs on a thread of its own, not on the window's.
    let found = dirs
        .subtitles
        .is_dir()
        .then(|| cache_key_for_file(media, i64::from(audio_index), &logic::spoken_tag(language)))
        .and_then(Result::ok)
        .map(|key| SubtitleCache::open(&dirs.subtitles, &key, media))
        .filter(|cache| !cache.cues().is_empty())
        .map(|cache| {
            (
                cache.srt_path().to_path_buf(),
                cache.language().map(str::to_string),
            )
        });
    let (srt, cached_language) = found.unzip();
    events.push(SpeechEvent::Cached {
        path: path.to_string(),
        srt,
        language: cached_language.flatten(),
        file,
        audio_index,
        spoken: language.map(str::to_string),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::Lang;

    #[test]
    fn the_confirmation_lists_the_parts_the_total_and_the_folder() {
        strings::set_language(Lang::En);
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
        assert_eq!(started, Err(Outcome::Failed(Fail::Engine)));
        let first = calls(dir.path());
        assert!(matches!(first.as_slice(), [c] if has_ng(c)), "{first:?}");
        // On the card: the retry on the processor fails too, and there is no third start.
        std::fs::remove_file(dir.path().join("calls")).unwrap();
        let started = start_server(&cfg, &engine, WhisperModel::Small, Gpu::Discrete);
        assert_eq!(started, Err(Outcome::Failed(Fail::Engine)));
        let both = calls(dir.path());
        assert_eq!(both.len(), 2, "{both:?}");
        assert!(!has_ng(&both[0]) && has_ng(&both[1]), "{both:?}");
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
}
