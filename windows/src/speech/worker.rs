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
use windows::Win32::Foundation::HWND;

use super::gpu::{self, GpuInfo};
use super::logic::{self, Gpu};
use super::models::{self, Placement};
use super::procs::{ExtractError, Server, ServerSlot, extract_chunk};
use super::{Dirs, Fail, Outcome, Phase, SpeechEvent, install};
use crate::dialogs::{self, Buttons};
use crate::strings::{self, Key};
use crate::video::engine::{CoreEvent, Events};
use lanterna_core::speech::coord::Feed;

/// What a run needs; all of it is decided on the UI thread.
pub struct Config {
    pub session: u64,
    /// The main window, as the owner of the confirmation dialog (an `HWND` as an integer).
    pub owner: isize,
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

/// Starts the thread of a run.
pub fn spawn(cfg: Config) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("lanterna-speech".into())
        .spawn(move || {
            let (events, session, slot) =
                (Arc::clone(&cfg.events), cfg.session, Arc::clone(&cfg.slot));
            let outcome = run(&cfg);
            slot.kill();
            cfg.feed.ended(cfg.feed_run);
            log::info!("speech: run {session} ended: {outcome:?}");
            events.push(CoreEvent::Speech(SpeechEvent::Finished {
                session,
                outcome,
            }));
        })?;
    Ok(())
}

fn send(cfg: &Config, event: SpeechEvent) {
    cfg.events.push(CoreEvent::Speech(event));
}

fn stopped(cfg: &Config) -> bool {
    cfg.stop.load(Ordering::SeqCst)
}

/// How long a server that answered its health check must stay alive and hold its port to be taken
/// for ours.
const PORT_SETTLE: Duration = Duration::from_millis(300);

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
    let gpu = models::apply(&models::DebugOverrides::from_env(), &gpu::hardware()).gpu;
    let effective = models::effective_speech_choice(cfg.choice, gpu.kind, gpu.vram);
    let model = logic::pick_model(effective, gpu.kind, cfg.turbo_rtf);
    log::info!(
        "speech: model {model:?} (choice {:?}, effective {:?}, card {:?} {} MiB, turbo {:?}x)",
        cfg.choice,
        effective,
        gpu.kind,
        gpu.vram / (1024 * 1024),
        cfg.turbo_rtf
    );
    if !cfg.ffmpeg.is_file() {
        return Outcome::Failed(Fail::MissingFfmpeg);
    }
    let missing = logic::missing_components(&cfg.dirs.models, model);
    if !missing.is_empty() {
        if missing.iter().any(|c| !c.is_pinned()) {
            return Outcome::Failed(Fail::Unavailable);
        }
        let text = confirm_text(&missing, &cfg.dirs.models);
        let agreed = dialogs::ask_unless_stopped(
            HWND(cfg.owner as *mut _),
            &text,
            Buttons::Download,
            &cfg.stop,
        );
        if stopped(cfg) {
            return Outcome::Cancelled;
        }
        if !agreed {
            return Outcome::Declined;
        }
        let mut phase = None;
        let downloaded = install::download_all(
            &missing,
            &cfg.dirs.models,
            &cfg.stop,
            |part, percent| {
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
            },
            |_| {},
        );
        if let Err(outcome) = downloaded {
            return outcome;
        }
    }
    if stopped(cfg) {
        return Outcome::Cancelled;
    }
    generate(cfg, model, &gpu)
}

/// What the generation loop in core needs from the Windows app: the server in its job object, ffmpeg
/// without a window, and the slot the window can kill.
struct Runtime<'a> {
    cfg: &'a Config,
    model: WhisperModel,
    gpu: &'a GpuInfo,
    /// Set after a recognition request failed on the graphics card: every later server of the run
    /// starts on the processor.
    cpu_only: bool,
}

impl GenerationRuntime for Runtime<'_> {
    fn start_server(&mut self) -> Result<u16, StartFailure> {
        let no_gpu = self.cpu_only || self.gpu.kind == Gpu::None;
        start_server(self.cfg, self.model, self.gpu, no_gpu)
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
    model: WhisperModel,
    gpu: &GpuInfo,
    no_gpu: bool,
) -> Result<u16, StartFailure> {
    match start_server_once(cfg, model, gpu, no_gpu) {
        // A server that was asked for the graphics card and quit before it was ready (the driver
        // listed a device but could not make a logical one, say) is started once more for the
        // processor.
        Err((_, true)) if !no_gpu && !stopped(cfg) => {
            log::warn!(
                "speech: whisper-server quit with the graphics card, retrying on the processor"
            );
            start_server_once(cfg, model, gpu, true).map_err(|(failure, _)| failure)
        }
        other => other.map_err(|(failure, _)| failure),
    }
}

/// One start of the server. The error says whether the program quit before it was ready.
fn start_server_once(
    cfg: &Config,
    model: WhisperModel,
    gpu: &GpuInfo,
    no_gpu: bool,
) -> Result<u16, (StartFailure, bool)> {
    let exe = catalog::WHISPER_RUNTIME.main_file(&cfg.dirs.models);
    let model_file = model.component().main_file(&cfg.dirs.models);
    let threads = logic::thread_count(std::thread::available_parallelism().map_or(4, usize::from));
    let placement = if no_gpu {
        Placement::Cpu
    } else {
        Placement::Gpu
    };
    let envs = logic::server_env(gpu, placement);
    // The port is chosen before the server binds it: when someone else wins the race, another one
    // is tried.
    start_with_fresh_port(PORT_ATTEMPTS, |port| {
        let args = logic::server_args(&model_file, port, threads, no_gpu);
        let log = std::fs::File::create(cfg.dirs.data.join("whisper-server.log")).ok();
        let server = Server::start(&exe, &args, &envs, log).map_err(|e| {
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

fn generate(cfg: &Config, model: WhisperModel, gpu: &GpuInfo) -> Outcome {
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
    let outcome = run_generation(
        &generation,
        &mut Runtime {
            cfg,
            model,
            gpu,
            cpu_only: false,
        },
        |event| send(cfg, speech_event(cfg.session, event)),
    );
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
    events: &Arc<Events>,
    dirs: &Dirs,
    media: &Path,
    path: &str,
    audio_index: u32,
    language: Option<&str>,
) {
    // The folder only exists once the feature was used; this runs on a thread of its own, not on the window's.
    let Some(found) = lookup_generation_cache(&dirs.subtitles, media, audio_index, language) else {
        return;
    };
    let event = SpeechEvent::Cached {
        path: path.to_string(),
        srt: found.srt,
        language: found.language,
        audio_index,
    };
    events.push(CoreEvent::Speech(event));
}

#[cfg(test)]
mod tests;
