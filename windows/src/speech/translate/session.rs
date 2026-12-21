//! Reading the source subtitles, starting the model server and translating them line by line.

use super::backend::{Backend, ensure_server};
use super::config::{Config, Source, phase, send, stopped};
use lanterna_core::speech::catalog;
use lanterna_core::speech::generation::StartFailure;
use lanterna_core::speech::process::{
    PORT_ATTEMPTS, PortStartError, confirm_port_is_ours, generate_api_key, start_with_fresh_port,
};
use lanterna_core::speech::translate::TranslateFail;
use lanterna_core::speech::translation::{
    TranslationConfig, TranslationEvent, TranslationFailure, TranslationOutcome, TranslationPhase,
    TranslationRuntime, TranslationSource, run_translation,
};
use lanterna_core::speech::whisper::wait_ready;
use lanterna_core::speech::{ChatClient, HttpTransport, LocalHttp, SpeechError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::speech::logic;
use crate::speech::models::Plan;
use crate::speech::procs::Server;
use crate::speech::{TFail, TOutcome, TPhase, TranslateEvent};

/// How long a server that answered its health check must stay alive and hold its port to be taken
/// for ours.
const PORT_SETTLE: Duration = Duration::from_millis(300);

/// A started `llama-server`: its port and the key it asks for (none in a test that points at a
/// server of its own).
pub(crate) type Started = (u16, Option<String>);

pub(crate) fn start_llama(cfg: &Config, plan: Plan) -> Result<Started, TOutcome> {
    phase(cfg, TPhase::Starting);
    let exe = catalog::LLAMA_SERVER.main_file(&cfg.dirs.models);
    let model = plan.model.component().main_file(&cfg.dirs.models);
    let threads = logic::thread_count(cfg.hardware.cpu.logical as usize);
    let envs = logic::server_env(&cfg.hardware.gpu, plan.placement);
    // Only a client that knows this key can use the server, whatever else listens on the machine.
    let key = generate_api_key();
    // The port is chosen before the server binds it: when someone else wins the race, another one
    // is tried.
    start_with_fresh_port(PORT_ATTEMPTS, |port| {
        let args = logic::llama_args_with_key(&model, port, plan.placement, threads, Some(&key));
        let log = std::fs::File::create(cfg.dirs.data.join("llama-server.log")).ok();
        let server = Server::start(&exe, &args, &envs, log).map_err(|e| {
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
                    log::info!(
                        "translate: llama-server ready in {:.1} s",
                        began.elapsed().as_secs_f64()
                    );
                    break;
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
        // Whatever answered the health check must be the child we started.
        if !confirm_port_is_ours(port, || cfg.slot.exited(), PORT_SETTLE) {
            log::warn!("translate: port {port} is not held by llama-server, trying another");
            cfg.slot.kill();
            return Err(PortStartError::PortTaken);
        }
        Ok(port)
    })
    .map(|port| (port, Some(key)))
    .map_err(|e| match e {
        PortStartError::Failed(outcome) => outcome,
        PortStartError::PortTaken | PortStartError::NoPort => TOutcome::Failed(TFail::Engine),
    })
}

#[cfg(test)]
pub(crate) fn translate(cfg: &Config, plan: Plan, backend: &mut Backend) -> TOutcome {
    translate_with(cfg, plan, backend, start_llama)
}

pub(crate) fn translate_with(
    cfg: &Config,
    plan: Plan,
    backend: &mut Backend,
    start_server: impl FnMut(&Config, Plan) -> Result<Started, TOutcome>,
) -> TOutcome {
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
        stamp_model: Some(plan.model.id()),
        covered_after_progress: true,
    };
    let mut runtime = Runtime {
        cfg,
        plan,
        backend,
        start_server,
    };
    let outcome = run_translation(&config, &mut runtime, |event| {
        send(cfg, translate_event(cfg.session, event))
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

/// What the translation loop in core needs from the Windows app: the `llama-server` of this run, started
/// when needed through `start_server` (a test can put another in its place).
struct Runtime<'a, S> {
    cfg: &'a Config,
    plan: Plan,
    backend: &'a mut Backend,
    start_server: S,
}

impl<S: FnMut(&Config, Plan) -> Result<Started, TOutcome>> TranslationRuntime for Runtime<'_, S> {
    fn client(&mut self) -> Result<(ChatClient, bool), StartFailure> {
        let (port, started_new) =
            ensure_server(self.cfg, self.plan, self.backend, &mut self.start_server).map_err(
                |outcome| match outcome {
                    TOutcome::Cancelled => StartFailure::Cancelled,
                    _ => StartFailure::Failed,
                },
            )?;
        let transport: Arc<dyn HttpTransport> = Arc::new(LocalHttp);
        let mut client = ChatClient::new(
            transport,
            &format!("http://127.0.0.1:{port}"),
            self.plan.model.id(),
        );
        if let Some(key) = &self.backend.key {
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
        self.backend.key = None;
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
