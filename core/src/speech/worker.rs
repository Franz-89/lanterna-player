//! One run of "generate subtitles" on its own thread, the same in every application: choose the
//! model, ask for and download what is missing, start `whisper-server`, then keep recognizing chunks
//! ahead of the playback position (the loop is [`super::generation`]). Everything it tells the
//! window goes through [`SpeechEvent`]s; it never touches the player.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use super::catalog::{Component, ModelChoice, WhisperModel, missing_components};
use super::coord::Feed;
use super::generation::{
    GenerationConfig, GenerationEvent, GenerationPhase, GenerationRuntime, SERVER_READY_TIMEOUT,
    StartFailure, lookup_generation_cache, run_generation,
};
use super::model_policy::{Gpu, Hardware, Placement, effective_speech_choice, pick_model};
use super::platform::{Ask, EnginePlan, Platform, Sentence, ask_user, download};
use super::process::{ChunkRequest, ExtractError, server_args, server_env, thread_count};
use super::request::Caller;
pub use super::run::Lookup;
use super::run::{AskKind, Dirs, Fail, Handle, Outcome, Phase, SpeechEvent, guarded};
use super::runtime::RuntimeKind;
use super::server::{self, ServerStart};

/// What a run needs; all of it is decided on the window's thread.
pub struct Config<P: Platform> {
    pub session: u64,
    pub media: PathBuf,
    pub duration: f64,
    /// Index among the file's own audio streams.
    pub audio_index: u32,
    pub ffmpeg: PathBuf,
    pub dirs: Dirs,
    pub choice: ModelChoice,
    /// The measured speed of the turbo model, in times real time.
    pub turbo_rtf: Option<f64>,
    /// ISO 639-1 code the user fixed, or `None` to detect.
    pub language: Option<String>,
    /// The longest line wanted, in characters; `None` leaves it to the recognizer.
    pub max_line: Option<u32>,
    pub variant: Option<&'static str>,
    /// The playback position, as `f64` bits, kept up to date by the window.
    pub position: Arc<AtomicU64>,
    /// What the window keeps to stop the run.
    pub handle: Handle<P::Server>,
    /// Tells the translations that follow the text when it grows; `feed_run` is this run's number in
    /// it.
    pub feed: Arc<Feed>,
    pub feed_run: u64,
    /// The words of the feature that asked and what it does when the run completes.
    pub caller: Caller,
}

/// Starts the thread of a run. It always ends with [`SpeechEvent::Finished`], with its server
/// stopped and the feed told, whatever happened in between. When the thread cannot start there is no
/// event: the feed is told here and the caller gets the error.
pub fn spawn<P: Platform>(platform: Arc<P>, cfg: Config<P>) -> io::Result<()> {
    let (feed, feed_run) = (Arc::clone(&cfg.feed), cfg.feed_run);
    // The thread starts the server, so it must outlive it: on Linux the kernel kills a child whose
    // parent thread exits.
    std::thread::Builder::new()
        .name("lanterna-speech".into())
        .spawn(move || {
            let outcome = run_to_end(&*platform, &cfg);
            platform.send(SpeechEvent::Finished {
                session: cfg.session,
                outcome,
            });
        })
        .map(|_| ())
        .inspect_err(|_| feed.ended(feed_run))
}

/// Runs everything of a run on the calling thread, then stops the server and tells the feed that the
/// generation is over.
fn run_to_end<P: Platform>(platform: &P, cfg: &Config<P>) -> Outcome {
    let outcome = guarded(
        "speech",
        cfg.session,
        Outcome::Failed(Fail::Unknown),
        || run(platform, cfg),
    );
    cfg.handle.slot.kill();
    cfg.feed.ended(cfg.feed_run);
    log::info!("speech: run {} ended: {outcome:?}", cfg.session);
    outcome
}

/// What a recognition will use on this computer, and what it has to download first.
pub(super) struct RecognitionPlan {
    engine: EnginePlan,
    hardware: Arc<Hardware>,
    gpu: Gpu,
    model: WhisperModel,
    pub(super) missing: Vec<&'static Component>,
}

impl RecognitionPlan {
    /// `None` when there is no engine and none that can be downloaded.
    pub(super) fn of<P: Platform>(
        platform: &P,
        models: &Path,
        choice: ModelChoice,
        turbo_rtf: Option<f64>,
    ) -> Option<RecognitionPlan> {
        let engine = EnginePlan::of(platform.engine(RuntimeKind::Whisper, models), models)?;
        let hardware = platform.hardware().hardware;
        // An engine that cannot use the graphics card works as if there were none.
        let gpu = if engine.gpu {
            hardware.gpu.kind
        } else {
            Gpu::None
        };
        // A saved "Accurate" that this card cannot run behaves as "Automatic".
        let effective = effective_speech_choice(choice, gpu, hardware.gpu.vram);
        let model = pick_model(effective, gpu, turbo_rtf);
        log::info!(
            "speech: model {model:?} (choice {choice:?}, effective {effective:?}, card {gpu:?} {} MiB, turbo speed {})",
            hardware.gpu.vram >> 20,
            turbo_rtf.map_or_else(|| "not measured".to_string(), |r| format!("{r:.1}x"))
        );
        let missing = missing_components(models, engine.download, model.component());
        Some(RecognitionPlan {
            engine,
            hardware,
            gpu,
            model,
            missing,
        })
    }
}

fn run<P: Platform>(platform: &P, cfg: &Config<P>) -> Outcome {
    let phase = |phase| {
        platform.send(SpeechEvent::Phase {
            session: cfg.session,
            phase,
        })
    };
    phase(Phase::Preparing);
    if !cfg.ffmpeg.is_file() {
        return Outcome::Failed(Fail::MissingFfmpeg);
    }
    let models = &cfg.dirs.models;
    let Some(plan) = RecognitionPlan::of(platform, models, cfg.choice, cfg.turbo_rtf) else {
        return Outcome::Failed(Fail::Unavailable);
    };
    let RecognitionPlan {
        engine,
        hardware,
        gpu,
        model,
        missing,
    } = plan;
    if !missing.is_empty() {
        if missing.iter().any(|c| !c.is_pinned()) {
            return Outcome::Failed(Fail::Unavailable);
        }
        let agreed = ask_user(
            platform,
            Ask {
                session: cfg.session,
                translation: false,
                kind: AskKind::Download,
                text: platform.text(Sentence::ConfirmRecognition {
                    question: cfg.caller.confirm_recognition,
                    components: &missing,
                    folder: models,
                }),
            },
            &cfg.handle.stop,
        );
        if cfg.handle.stopped() {
            return Outcome::Cancelled;
        }
        if !agreed {
            return Outcome::Declined;
        }
        let mut last = None;
        let report = |part, percent| {
            if last != Some(part) {
                last = Some(part);
                phase(Phase::Downloading(part));
            }
            platform.send(SpeechEvent::Progress {
                session: cfg.session,
                percent,
            });
        };
        if let Err(e) = download(platform, &missing, models, &cfg.handle.stop, report, |_| {}) {
            return e.into();
        }
    }
    if cfg.handle.stopped() {
        return Outcome::Cancelled;
    }
    let generation = GenerationConfig {
        subtitles_dir: &cfg.dirs.subtitles,
        media: &cfg.media,
        duration: cfg.duration,
        audio_index: cfg.audio_index,
        language: cfg.language.as_deref(),
        variant: cfg.variant,
        max_line: cfg.max_line,
        phrases: cfg.caller.phrases,
        model,
        position: &cfg.position,
        stop: &cfg.handle.stop,
        feed: &cfg.feed,
        feed_run: cfg.feed_run,
        on_complete: cfg.caller.on_complete.as_ref(),
    };
    let mut runtime = Runtime {
        platform,
        cfg,
        exe: &engine.exe,
        model,
        hardware: &hardware,
        cpu_only: gpu == Gpu::None,
    };
    run_generation(&generation, &mut runtime, |event| {
        platform.send(event_of(cfg.session, event));
    })
    .into()
}

/// What the loop reports, as the event of the run `session`.
fn event_of(session: u64, event: GenerationEvent) -> SpeechEvent {
    match event {
        GenerationEvent::Phase(phase) => SpeechEvent::Phase {
            session,
            phase: match phase {
                GenerationPhase::Generating => Phase::Generating,
                GenerationPhase::Waiting => Phase::Waiting,
            },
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

/// What the generation loop needs around it: the graphics-card start with its fallback to the
/// processor, and the slot the window can kill.
struct Runtime<'a, P: Platform> {
    platform: &'a P,
    cfg: &'a Config<P>,
    exe: &'a Path,
    model: WhisperModel,
    hardware: &'a Hardware,
    /// There is no card to use, or a recognition request failed on it: every server of the run
    /// starts on the processor.
    cpu_only: bool,
}

impl<P: Platform> Runtime<'_, P> {
    /// One start of the server. The error says whether the program quit before it was ready.
    fn start_once(&self, cpu: bool) -> Result<u16, (StartFailure, bool)> {
        let model_file = self.model.component().main_file(&self.cfg.dirs.models);
        let threads = thread_count(std::thread::available_parallelism().map_or(4, usize::from));
        // The recognition runs on the card the hardware reading chose, never on another one a laptop
        // may also have; on the processor the variable is cleared.
        let placement = if cpu { Placement::Cpu } else { Placement::Gpu };
        let start = ServerStart {
            name: "whisper-server",
            exe: self.exe,
            envs: &server_env(&self.hardware.gpu, placement),
            data: &self.cfg.dirs.data,
            timeout: SERVER_READY_TIMEOUT,
        };
        server::start(self.platform, &self.cfg.handle, &start, |port| {
            server_args(&model_file, port, threads, cpu)
        })
    }
}

impl<P: Platform> GenerationRuntime for Runtime<'_, P> {
    fn start_server(&mut self) -> Result<u16, StartFailure> {
        let started = match self.start_once(self.cpu_only) {
            // A server that was asked for the graphics card and quit before it was ready (the driver
            // listed a device but could not make a logical one, say) is started once more for the
            // processor.
            Err((_, true)) if !self.cpu_only && !self.cfg.handle.stopped() => {
                log::warn!(
                    "speech: whisper-server quit with the graphics card, retrying on the processor"
                );
                self.start_once(true)
            }
            other => other,
        };
        started.map_err(|(failure, _)| failure)
    }

    fn fallback_to_cpu(&mut self) {
        log::warn!("speech: recognition failed, starting the next server on the processor");
        self.cpu_only = true;
    }

    fn stop_server(&mut self) {
        self.cfg.handle.slot.kill();
    }

    fn extract(
        &mut self,
        start: f64,
        length: f64,
        timeout: Duration,
    ) -> Result<Vec<u8>, ExtractError> {
        self.platform.extract_chunk(
            &ChunkRequest {
                ffmpeg: &self.cfg.ffmpeg,
                media: &self.cfg.media,
                start,
                duration: length,
                audio_index: self.cfg.audio_index,
                timeout,
            },
            &self.cfg.handle.stop,
        )
    }
}

/// Looks in the folder `subtitles` for generated subtitles from before. It always answers, with an
/// event to send to the window. Reads the disk: not for the window's thread.
pub fn look_up(subtitles: &Path, lookup: Lookup) -> SpeechEvent {
    let Lookup {
        path,
        duration,
        file,
        audio_index,
        spoken,
        variant,
    } = lookup;
    let found = lookup_generation_cache(
        subtitles,
        Path::new(&path),
        audio_index,
        spoken.as_deref(),
        variant,
        duration,
    );
    let (percent, complete) = found
        .as_ref()
        .map_or((0, false), |found| (found.percent, found.complete));
    let (srt, language) = found.map_or((None, None), |found| (found.srt, found.language));
    SpeechEvent::Cached {
        srt,
        language,
        file,
        audio_index,
        spoken,
        percent,
        complete,
    }
}

#[cfg(test)]
mod tests;
