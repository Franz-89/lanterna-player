//! One run of "generate subtitles" on its own thread: choose the model, ask and download what is
//! missing, start whisper-server, then keep recognizing chunks ahead of the playback position.
//! Everything it tells the window goes through [`SpeechEvent`]s; it never touches mpv.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use lanterna_core::speech::catalog::{self, Component, WhisperModel};
use lanterna_core::speech::generation::{
    GenerationConfig, GenerationEvent, GenerationFailure, GenerationOutcome, GenerationPhase,
    GenerationRuntime, SERVER_READY_TIMEOUT, StartFailure, await_ready, lookup_generation_cache,
    run_generation,
};
use lanterna_core::speech::process::{
    PORT_ATTEMPTS, PortStartError, confirm_port_is_ours, start_with_fresh_port,
};
use lanterna_core::speech::whisper::wait_ready;

use super::logic::{self, Gpu};
use super::models::{self, Placement};
use super::procs::{ExtractError, Server, ServerSlot, extract_chunk};
use super::{Dirs, Events, Fail, Outcome, Phase, SpeechEvent, ask_unless_stopped, gpu, install};
use crate::i18n;
use crate::i18n::Key;
use lanterna_core::speech::coord::Feed;
use lanterna_core::speech::runtime::{self, Engine, Resolution, RuntimeKind};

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
    /// Copy the finished subtitles next to the video (the setting when the run started).
    pub save_next_to_video: bool,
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
            // A panic must still end the run: the window waits for this event.
            let outcome =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_to_end(&cfg)))
                    .unwrap_or_else(|_| {
                        log::error!("speech: run {} panicked", cfg.session);
                        cfg.slot.kill();
                        cfg.feed.ended(cfg.feed_run);
                        Outcome::Failed(Fail::Unknown)
                    });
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
            i18n::text_with(
                Key::SpeechDownloadItem,
                &[
                    ("name", i18n::text(name)),
                    ("size", &logic::megabytes(c.size).to_string()),
                ],
            )
        })
        .collect();
    let total = logic::megabytes(logic::total_bytes(components)).to_string();
    i18n::text_with(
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
    let (found, download) =
        match runtime::resolve_runtime_here(&cfg.dirs.models, RuntimeKind::Whisper) {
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
    // A saved "Accurate" that this card cannot run behaves as "Auto" (like the other two apps).
    let effective = models::effective_speech_choice(cfg.choice, gpu, gpu::hardware().gpu.vram);
    let model = logic::pick_model(effective, gpu, cfg.turbo_rtf);
    log::info!(
        "speech: model {model:?} (choice {:?}, effective {effective:?}, card {gpu:?}, turbo speed {})",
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

/// How long the server must stay alive after it answered before its port counts as ours.
const PORT_SETTLE: Duration = Duration::from_millis(300);

/// What the generation loop in core needs from the Linux app: the engine found for this system, the
/// graphics-card start with its fallback to the processor, and the slot the window can kill.
struct Runtime<'a> {
    cfg: &'a Config,
    engine: &'a Engine,
    model: WhisperModel,
    gpu: Gpu,
    /// Set after a recognition request failed: every later server of the run starts on the processor.
    cpu_only: bool,
}

impl GenerationRuntime for Runtime<'_> {
    fn start_server(&mut self) -> Result<u16, StartFailure> {
        let gpu = if self.cpu_only { Gpu::None } else { self.gpu };
        start_server(self.cfg, self.engine, self.model, gpu)
    }

    fn fallback_to_cpu(&mut self) {
        log::warn!("speech: recognition failed, starting the next server on the processor");
        self.cpu_only = true;
    }

    fn stop_server(&mut self) {
        self.cfg.slot.kill();
    }

    fn extract(
        &mut self,
        start: f64,
        length: f64,
        timeout: Duration,
    ) -> Result<Vec<u8>, ExtractError> {
        extract_chunk(
            &self.cfg.ffmpeg,
            &self.cfg.media,
            start,
            length,
            self.cfg.audio_index,
            &self.cfg.stop,
            timeout,
        )
    }
}

/// Starts whisper-server and waits until the model is loaded.
fn start_server(
    cfg: &Config,
    engine: &Engine,
    model: WhisperModel,
    gpu: Gpu,
) -> Result<u16, StartFailure> {
    match start_server_once(cfg, engine, model, gpu == Gpu::None) {
        // A server that was asked for the graphics card and quit before it was ready (the driver
        // listed a device but could not make a logical one, say) is started once more for the
        // processor.
        Err((_, true)) if gpu != Gpu::None && !stopped(cfg) => {
            log::warn!(
                "speech: whisper-server quit with the graphics card, retrying on the processor"
            );
            start_server_once(cfg, engine, model, true).map_err(|(failure, _)| failure)
        }
        other => other.map_err(|(failure, _)| failure),
    }
}

/// One start of the server. The error says whether the program quit before it was ready.
fn start_server_once(
    cfg: &Config,
    engine: &Engine,
    model: WhisperModel,
    no_gpu: bool,
) -> Result<u16, (StartFailure, bool)> {
    let exe = &engine.exe;
    let model_file = model.component().main_file(&cfg.dirs.models);
    let threads = logic::thread_count(std::thread::available_parallelism().map_or(4, usize::from));
    // The port is chosen before the server binds it: when someone else wins the race, another one
    // is tried.
    start_with_fresh_port(PORT_ATTEMPTS, |port| {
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
            PortStartError::Failed((StartFailure::Failed, false))
        })?;
        cfg.slot.set(server);
        await_ready(
            "whisper-server",
            &cfg.stop,
            SERVER_READY_TIMEOUT,
            || wait_ready(port, Duration::from_millis(500)).is_ok(),
            || cfg.slot.exited(),
        )
        .map_err(PortStartError::Failed)?;
        // Whatever answered the health check must be the child we started.
        if !confirm_port_is_ours(port, || cfg.slot.exited(), PORT_SETTLE) {
            log::warn!("speech: port {port} is not held by whisper-server, trying another");
            cfg.slot.kill();
            return Err(PortStartError::PortTaken);
        }
        Ok(port)
    })
    .map_err(|e| match e {
        PortStartError::Failed(failure) => failure,
        PortStartError::PortTaken | PortStartError::NoPort => (StartFailure::Failed, false),
    })
}

fn generate(cfg: &Config, engine: &Engine, model: WhisperModel, gpu: Gpu) -> Outcome {
    let generation = GenerationConfig {
        subtitles_dir: &cfg.dirs.subtitles,
        media: &cfg.media,
        duration: cfg.duration,
        audio_index: cfg.audio_index,
        language: cfg.language.as_deref(),
        model,
        position: &cfg.position,
        stop: &cfg.stop,
        feed: &cfg.feed,
        feed_run: cfg.feed_run,
        save_next_to_video: cfg.save_next_to_video,
    };
    let mut runtime = Runtime {
        cfg,
        engine,
        model,
        gpu,
        cpu_only: false,
    };
    let outcome = run_generation(&generation, &mut runtime, |event| {
        send(cfg, speech_event(cfg.session, event))
    });
    match outcome {
        GenerationOutcome::Complete => Outcome::Complete,
        GenerationOutcome::Cancelled => Outcome::Cancelled,
        GenerationOutcome::Failed(GenerationFailure::Engine) => Outcome::Failed(Fail::Engine),
        GenerationOutcome::Failed(GenerationFailure::Disk) => Outcome::Failed(Fail::Disk),
        GenerationOutcome::Failed(GenerationFailure::Unknown) => Outcome::Failed(Fail::Unknown),
    }
}

/// What the loop reports, as the event of this run.
fn speech_event(session: u64, event: GenerationEvent) -> SpeechEvent {
    match event {
        GenerationEvent::Phase(GenerationPhase::Generating) => SpeechEvent::Phase {
            session,
            phase: Phase::Generating,
        },
        GenerationEvent::Phase(GenerationPhase::Waiting) => SpeechEvent::Phase {
            session,
            phase: Phase::Waiting,
        },
        GenerationEvent::Progress(percent) => SpeechEvent::Progress { session, percent },
        GenerationEvent::Track { srt, language } => SpeechEvent::Track {
            session,
            srt,
            language,
        },
        GenerationEvent::Measured(rtf) => SpeechEvent::Measured { session, rtf },
    }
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
    let found = lookup_generation_cache(&dirs.subtitles, media, audio_index, language);
    let (srt, cached_language) = found.map(|found| (found.srt, found.language)).unzip();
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
mod tests;
