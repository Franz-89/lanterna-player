//! One translation on its own thread: read the subtitles to translate, make sure the engine is there
//! (a model on this computer), then translate from the
//! playback position onwards, ten lines at a time, into a second cache entry that the window shows
//! as a track. Like the generation it never touches the player; it only sends [`TranslateEvent`]s.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use lanterna_core::speech::catalog::{self, Component};
use lanterna_core::speech::generation::StartFailure;
use lanterna_core::speech::source::TrackSource;
use lanterna_core::speech::translate::TranslateFail;
use lanterna_core::speech::translation::{
    TranslationConfig, TranslationEvent, TranslationFailure, TranslationOutcome, TranslationPhase,
    TranslationRuntime, TranslationSource, run_translation,
};
use lanterna_core::speech::whisper::wait_ready;
use lanterna_core::speech::{
    ChatClient, HttpTransport, LocalHttp, SpeechError, TranslationChoice, TranslationModel,
};

use super::logic;
use super::models::{self, Capacity, Why};
use super::procs::{
    PORT_ATTEMPTS, PortStartError, Server, ServerSlot, confirm_port_is_ours, generate_api_key,
    start_with_fresh_port,
};
use super::{
    AskKind, Dirs, Events, Fail, Outcome, SpeechEvent, TFail, TOutcome, TPhase, TranslateEvent,
    ask_with, install,
};
use crate::strings::{self, Key};
use lanterna_core::speech::coord::Feed;
use lanterna_core::speech::runtime::{self, Resolution, RuntimeKind};

/// Where the lines to translate come from.
#[derive(Debug, Clone)]
pub enum Source {
    /// The generated subtitles of this cache entry: they grow while the translation follows them.
    Generated { key: String },
    /// A subtitle track, read once.
    Track(TrackSource),
}

/// What a translation needs; all of it is decided on the window thread.
pub struct Config {
    pub session: u64,
    /// A background run must never prompt, even if a model disappeared.
    pub silent: bool,
    /// An opt-in from the settings can prepare the engine with no subtitle selected.
    pub setup_only: bool,
    /// Where the run reports, and asks its questions.
    pub events: Arc<Events>,
    pub media: PathBuf,
    pub duration: f64,
    pub ffmpeg: PathBuf,
    pub dirs: Dirs,
    /// The translation model setting and what this Mac's GPU can hold: together they say which of the
    /// two Hy-MT3 models this run uses (see [`models::choose`]).
    pub choice: TranslationChoice,
    pub capacity: Capacity,
    pub source: Source,
    /// Tells translations of different subtitle tracks of one file apart.
    pub source_tag: String,
    /// Target language code and its English name for the prompt.
    pub target: String,
    pub target_name: String,
    pub position: Arc<AtomicU64>,
    pub stop: Arc<AtomicBool>,
    pub slot: Arc<ServerSlot>,
    /// Says when the generated text grows and whether it still can.
    pub feed: Arc<Feed>,
    /// Copy the finished subtitles next to the video (the setting when the run started).
    pub save_next_to_video: bool,
}

#[cfg(test)]
pub use lanterna_core::speech::cache::translation_cache_tag as cache_tag;

/// Finds the saved SRT of this translation when its cache entry has lines, and whether it covers the
/// whole file. Reads the disk: not for the window thread.
pub fn check_cache(
    dirs: &Dirs,
    media: &Path,
    target: &str,
    source_tag: &str,
    duration: f64,
) -> Option<(PathBuf, bool)> {
    lanterna_core::speech::cache::lookup_translation(
        &dirs.subtitles,
        media,
        target,
        source_tag,
        duration,
    )
}

/// Whether the local translation engine or the model `model` must be downloaded (or cannot be had at
/// all): the answer a run without prompts needs before it starts. Reads the disk.
pub fn local_missing(root: &Path, model: TranslationModel) -> bool {
    match local_plan(
        runtime::resolve_runtime_here(root, RuntimeKind::Llama),
        root,
    ) {
        LocalPlan::Ready { download, .. } => {
            !logic::missing_translation_components(root, download, model).is_empty()
        }
        LocalPlan::Unavailable => true,
    }
}

pub fn spawn(cfg: Config) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("lanterna-translate".into())
        .spawn(move || {
            let (events, session, slot) =
                (Arc::clone(&cfg.events), cfg.session, Arc::clone(&cfg.slot));
            let outcome = run(&cfg);
            slot.kill();
            log::info!("translate: run {session} ended: {outcome:?}");
            events.push(SpeechEvent::Translate(TranslateEvent::Finished {
                session,
                outcome,
            }));
        })?;
    Ok(())
}

fn send(cfg: &Config, event: TranslateEvent) {
    cfg.events.push(SpeechEvent::Translate(event));
}

fn phase(cfg: &Config, phase: TPhase) {
    send(
        cfg,
        TranslateEvent::Phase {
            session: cfg.session,
            phase,
        },
    );
}

fn stopped(cfg: &Config) -> bool {
    cfg.stop.load(Ordering::SeqCst)
}

/// A question of this run: `true` when the user agreed.
fn ask(cfg: &Config, text: String, kind: AskKind, link: Option<String>) -> bool {
    ask_with(
        &cfg.events,
        cfg.session,
        text,
        (kind, link),
        true,
        &cfg.stop,
    )
}

/// Why local translation cannot run on this Mac, in the user's words.
pub fn unavailable_reason_text(why: Why) -> String {
    let reason = match why {
        Why::NoAppleChip => strings::text(Key::TranslationNeedsAppleChip).to_string(),
        Why::NeedsMemory { ram_gib } => {
            strings::text_with(Key::TranslationNeedsGpu, &[("size", &ram_gib.to_string())])
        }
    };
    strings::text_with(Key::TranslationUnavailable, &[("reason", &reason)])
}

/// The reason a request to the local translation server failed, in the user's language.
pub fn failure_text(fail: logic::TranslateFail) -> String {
    use logic::TranslateFail as F;
    let key = match fail {
        F::Network => Key::TranslationReasonNetwork,
        F::Timeout => Key::TranslationReasonTimeout,
        F::Server(code) => {
            return strings::text_with(
                Key::TranslationReasonServer,
                &[("code", &code.to_string())],
            );
        }
        F::Other => Key::TranslationReasonOther,
    };
    strings::text(key).to_string()
}

/// What the confirmation of the local model says: the parts, the total, the folder, and a note
/// about the old translation model when one is on disk (it is deleted once the new one is verified).
pub fn confirm_text(components: &[&Component], folder: &Path) -> String {
    let items: Vec<String> = components
        .iter()
        .map(|c| {
            let name = match c.id {
                id if id == catalog::HY_MT3_ACCURATE.id => Key::TranslationComponentModelAccurate,
                id if id == catalog::HY_MT3_LIGHT.id => Key::TranslationComponentModelLight,
                _ => Key::TranslationComponentEngine,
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
    let mut text = strings::text_with(
        Key::TranslationConfirmDownload,
        &[
            ("items", &items.join("\n")),
            ("total", &total),
            ("folder", &folder.to_string_lossy()),
        ],
    );
    if !logic::legacy_translation_files(folder).is_empty() {
        let size = logic::megabytes(logic::legacy_translation_bytes(folder)).to_string();
        text.push('\n');
        text.push_str(&strings::text_with(
            Key::TranslationConfirmDeleteOld,
            &[("size", &size)],
        ));
    }
    text
}

/// Held while a model file is verified and the old one is removed on its account: runs of different
/// sessions never see one of them half done.
static MODEL_FILES: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Removes the old translation model only after `model` has been verified by SHA-256 (just downloaded
/// and still there, or verified on disk here) and the run was not cancelled meanwhile. Returns the bytes
/// freed.
fn cleanup_legacy_if_verified(
    root: &Path,
    model: &Component,
    just_downloaded: bool,
    stop: &AtomicBool,
) -> u64 {
    if logic::legacy_translation_files(root).is_empty() {
        return 0;
    }
    let _files = MODEL_FILES.lock().unwrap_or_else(|e| e.into_inner());
    let verified = if just_downloaded {
        model.main_file(root).is_file()
    } else {
        install::verify_component(root, model)
    };
    // Hashing takes long: a cancellation that came meanwhile leaves the old model where it is.
    logic::cleanup_legacy(root, verified && !stop.load(Ordering::SeqCst))
}

/// `llama-server` on this Mac, started when needed.
struct Backend {
    exe: PathBuf,
    port: Option<u16>,
    /// The key the running server was started with (a restart makes a new one).
    api_key: Option<String>,
    /// Tests can point directly at an already-running loopback server instead of spawning `llama-server`.
    #[cfg(test)]
    fixed_port: bool,
}

impl Backend {
    /// The server died: the next request starts it again.
    fn forget_if_exited(&mut self, slot: &ServerSlot) {
        #[cfg(test)]
        if self.fixed_port {
            return;
        }
        if slot.exited() {
            self.port = None;
            self.api_key = None;
        }
    }

    fn new(exe: PathBuf) -> Self {
        Backend {
            exe,
            port: None,
            api_key: None,
            #[cfg(test)]
            fixed_port: false,
        }
    }
}

/// What the local engine needs before it can start.
enum LocalPlan {
    /// This computer cannot translate locally in this version (no engine can be had).
    Unavailable,
    Ready {
        exe: PathBuf,
        download: Option<&'static Component>,
    },
}

/// Where the engine comes from: the search of [`runtime::resolve_runtime_here`], and "unavailable" when
/// there is no engine and none that can be downloaded (the Flatpak, or a release not published yet).
fn local_plan(resolution: Resolution, models: &Path) -> LocalPlan {
    match resolution {
        Resolution::Found(engine) => LocalPlan::Ready {
            exe: engine.exe,
            download: None,
        },
        Resolution::Download(component) if component.is_pinned() => LocalPlan::Ready {
            exe: component.main_file(models),
            download: Some(component),
        },
        Resolution::Download(_) | Resolution::Unavailable => LocalPlan::Unavailable,
    }
}

fn run(cfg: &Config) -> TOutcome {
    phase(cfg, TPhase::Preparing);
    let Some(model) = models::choose(cfg.choice, &cfg.capacity) else {
        // An Intel Mac has no engine at all; an Apple Silicon Mac always has the room for the Light model.
        let why = models::availability(TranslationModel::Light, &cfg.capacity)
            .err()
            .unwrap_or(Why::NoAppleChip);
        if !cfg.silent {
            ask(cfg, unavailable_reason_text(why), AskKind::Ok, None);
        }
        return TOutcome::Declined;
    };
    let LocalPlan::Ready { exe, download } = local_plan(
        runtime::resolve_runtime_here(&cfg.dirs.models, RuntimeKind::Llama),
        &cfg.dirs.models,
    ) else {
        if cfg.silent {
            return TOutcome::Declined;
        }
        ask(
            cfg,
            strings::text(Key::SpeechErrorUnavailable).to_string(),
            AskKind::Ok,
            None,
        );
        return TOutcome::Declined;
    };
    let component = model.component();
    let missing = logic::missing_translation_components(&cfg.dirs.models, download, model);
    let mut downloaded_model = false;
    if !missing.is_empty() {
        if cfg.silent {
            return TOutcome::Declined;
        }
        if missing.iter().any(|c| !c.is_pinned()) {
            return TOutcome::Failed(TFail::Download(Fail::Unavailable));
        }
        let text = confirm_text(&missing, &cfg.dirs.models);
        let agreed = ask(cfg, text, AskKind::Download, None);
        if stopped(cfg) {
            return TOutcome::Cancelled;
        }
        if !agreed {
            return TOutcome::Declined;
        }
        phase(cfg, TPhase::Downloading);
        let downloaded =
            install::download_all(&missing, &cfg.dirs.models, &cfg.stop, |_, percent| {
                send(
                    cfg,
                    TranslateEvent::Progress {
                        session: cfg.session,
                        percent,
                    },
                );
            });
        if let Err(outcome) = downloaded {
            return match outcome {
                Outcome::Cancelled => TOutcome::Cancelled,
                Outcome::Failed(fail) => TOutcome::Failed(TFail::Download(fail)),
                _ => TOutcome::Failed(TFail::Unknown),
            };
        }
        downloaded_model = missing.iter().any(|c| c.id == component.id);
    }
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    cleanup_legacy_if_verified(&cfg.dirs.models, component, downloaded_model, &cfg.stop);
    let mut backend = Backend::new(exe);
    if cfg.setup_only {
        TOutcome::Complete
    } else {
        translate(cfg, model, &mut backend)
    }
}

/// A started `llama-server`: its port and the key it was started with.
struct Started {
    port: u16,
    key: String,
}

fn start_llama(cfg: &Config, exe: &Path, model: TranslationModel) -> Result<Started, TOutcome> {
    phase(cfg, TPhase::Starting);
    let model = model.component().main_file(&cfg.dirs.models);
    // One key per server: a restart gets a new one, and nothing else on the machine can use the port.
    let key = generate_api_key();
    start_with_fresh_port(PORT_ATTEMPTS, |port| {
        start_llama_on(cfg, exe, &model, port, &key)
    })
    .map(|port| Started { port, key })
    .map_err(|e| match e {
        PortStartError::Failed(outcome) => outcome,
        PortStartError::PortTaken | PortStartError::NoPort => TOutcome::Failed(TFail::Engine),
    })
}

fn start_llama_on(
    cfg: &Config,
    exe: &Path,
    model: &Path,
    port: u16,
    key: &str,
) -> Result<u16, PortStartError<TOutcome>> {
    let log = std::fs::File::create(cfg.dirs.data.join("llama-server.log")).ok();
    let args = logic::llama_args(model, port, Some(key));
    let server = Server::start(exe, &args, log).map_err(|e| {
        log::warn!("translate: cannot start {}: {e}", exe.display());
        PortStartError::Failed(TOutcome::Failed(TFail::Engine))
    })?;
    cfg.slot.set(server);
    let began = Instant::now();
    let deadline = began + Duration::from_secs(240);
    loop {
        if stopped(cfg) {
            return Err(PortStartError::Failed(TOutcome::Cancelled));
        }
        match wait_ready(port, Duration::from_millis(500)) {
            Ok(()) => {
                // The answer may come from another process that took the port first.
                if !confirm_port_is_ours(port, || cfg.slot.exited(), Duration::from_millis(300)) {
                    log::warn!(
                        "translate: port {port} is not held by llama-server, trying another"
                    );
                    cfg.slot.kill();
                    return Err(PortStartError::PortTaken);
                }
                log::info!(
                    "translate: llama-server ready in {:.1} s",
                    began.elapsed().as_secs_f64()
                );
                return Ok(port);
            }
            Err(_) if cfg.slot.exited() || Instant::now() >= deadline => {
                log::warn!("translate: llama-server did not become ready");
                return Err(PortStartError::Failed(if stopped(cfg) {
                    TOutcome::Cancelled
                } else {
                    TOutcome::Failed(TFail::Engine)
                }));
            }
            Err(_) => {}
        }
    }
}

fn translate(cfg: &Config, model: TranslationModel, backend: &mut Backend) -> TOutcome {
    let source = match &cfg.source {
        Source::Generated { key } => TranslationSource::Generated { key },
        Source::Track(track) => TranslationSource::Track(track),
    };
    let config = TranslationConfig {
        subtitles_dir: &cfg.dirs.subtitles,
        media: &cfg.media,
        duration: cfg.duration,
        ffmpeg: &cfg.ffmpeg,
        source,
        source_tag: &cfg.source_tag,
        target: &cfg.target,
        target_name: &cfg.target_name,
        position: &cfg.position,
        stop: &cfg.stop,
        feed: &cfg.feed,
        save_next_to_video: cfg.save_next_to_video,
        stamp_model: Some(model.id()),
        covered_after_progress: true,
    };
    let mut runtime = Runtime {
        cfg,
        model,
        backend,
    };
    let outcome = run_translation(&config, &mut runtime, |event| {
        send(cfg, translate_event(cfg.session, event));
    });
    match outcome {
        TranslationOutcome::Complete => TOutcome::Complete,
        TranslationOutcome::UpTo => TOutcome::UpTo,
        TranslationOutcome::Cancelled => TOutcome::Cancelled,
        TranslationOutcome::Failed(failure) => TOutcome::Failed(match failure {
            TranslationFailure::MissingFfmpeg => TFail::MissingFfmpeg,
            TranslationFailure::Source => TFail::Source,
            TranslationFailure::Unknown => TFail::Unknown,
            TranslationFailure::Engine => TFail::Engine,
            TranslationFailure::Service(fail) => TFail::Service(fail),
        }),
    }
}

/// What the translation loop in core needs from the macOS bridge: the `llama-server` of this run,
/// started when needed.
struct Runtime<'a> {
    cfg: &'a Config,
    model: TranslationModel,
    backend: &'a mut Backend,
}

impl TranslationRuntime for Runtime<'_> {
    fn client(&mut self) -> Result<(ChatClient, bool), StartFailure> {
        let (port, started_new) = match self.backend.port {
            #[cfg(test)]
            Some(p) if self.backend.fixed_port => (p, false),
            Some(p) if !self.cfg.slot.exited() => (p, false),
            _ => match start_llama(self.cfg, &self.backend.exe, self.model) {
                Ok(started) => {
                    self.backend.port = Some(started.port);
                    self.backend.api_key = Some(started.key);
                    (started.port, true)
                }
                Err(TOutcome::Cancelled) => return Err(StartFailure::Cancelled),
                Err(_) => return Err(StartFailure::Failed),
            },
        };
        let transport: Arc<dyn HttpTransport> = Arc::new(LocalHttp);
        let mut client = ChatClient::new(
            transport,
            &format!("http://127.0.0.1:{port}"),
            self.model.id(),
        );
        if let Some(key) = &self.backend.api_key {
            client = client.with_api_key(key);
        }
        client.timeout = Duration::from_secs(180);
        Ok((client, started_new))
    }

    fn server_running(&self) -> bool {
        self.backend.port.is_some()
    }

    fn stop_server(&mut self) {
        self.cfg.slot.kill();
        self.backend.port = None;
        self.backend.api_key = None;
    }

    fn request_failed(&mut self) {
        self.backend.forget_if_exited(&self.cfg.slot);
    }

    fn is_final(&self, fail: TranslateFail) -> bool {
        logic::is_final(fail)
    }

    fn describe_failure(&self, e: &SpeechError) -> String {
        logic::describe_failure(e)
    }
}

/// What the loop reports, as the event of this run.
fn translate_event(session: u64, event: TranslationEvent) -> TranslateEvent {
    match event {
        TranslationEvent::Phase(TranslationPhase::Translating) => TranslateEvent::Phase {
            session,
            phase: TPhase::Translating,
        },
        TranslationEvent::Phase(TranslationPhase::Waiting) => TranslateEvent::Phase {
            session,
            phase: TPhase::Waiting,
        },
        TranslationEvent::Progress(percent) => TranslateEvent::Progress { session, percent },
        TranslationEvent::Covered(ranges) => TranslateEvent::Covered { session, ranges },
        TranslationEvent::Track(srt) => TranslateEvent::Track { session, srt },
    }
}

#[cfg(test)]
mod tests;
