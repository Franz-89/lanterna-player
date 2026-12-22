//! One translation on its own thread, the same in every application: make sure the engine and the
//! model are there (both on this computer), check once whether a processor without a graphics card is
//! fast enough, then translate from the playback position onwards into a second cache entry that the
//! window shows as a track (the loop is [`super::translation`]). Like the generation it never touches
//! the player; it only sends [`TranslateEvent`]s.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use super::cache::lookup_translation;
use super::catalog::{
    Component, CpuCheck, TranslationChoice, TranslationModel, cleanup_legacy,
    legacy_translation_files, missing_components,
};
use super::coord::Feed;
use super::generation::StartFailure;
use super::model_policy::{
    CalibrationOutcome, CpuState, DebugOverrides, Hardware, Placement, Plan, Why, availability,
    calibration_limit, capacity, choose_translation, to_save,
};
use super::platform::{Ask, EnginePlan, Platform, Sentence, download, verify_component};
use super::process::{
    ManagedChild, ServerSlot, generate_api_key, llama_args_with_key, server_env, thread_count,
};
use super::run::{
    AskKind, Dirs, Fail, Handle, SpeechEvent, TFail, TOutcome, TPhase, TranslateEvent, guarded,
};
use super::runtime::RuntimeKind;
use super::server::{self, ServerStart};
use super::sidecar;
use super::source::TrackSource;
use super::translate::{ChatClient, LocalHttp, describe_failure, translate_failure};
use super::translation::{
    CalibrationRun, TranslationConfig, TranslationEvent, TranslationPhase, TranslationRuntime,
    TranslationSource, run_cpu_calibration, run_translation,
};

/// How long a started server may take to load its model.
const SERVER_READY_TIMEOUT: Duration = Duration::from_secs(240);
/// How long the server may take to translate one batch.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(180);

/// Where the lines to translate come from.
#[derive(Debug, Clone)]
pub enum Source {
    /// The generated subtitles of this cache entry: they grow while the translation follows them.
    Generated { key: String },
    /// A subtitle track, read once.
    Track(TrackSource),
}

/// What a translation needs; all of it is decided on the window's thread.
pub struct Config<P: Platform> {
    pub session: u64,
    /// A background resumption must never ask, even if a model disappeared.
    pub silent: bool,
    /// Only gets the engine and the model ready (the question, the download, the processor check) and
    /// ends: the opt-in of the automatic translation, before there is anything to translate.
    pub setup_only: bool,
    /// The translation model the user chose (or automatic) and the hardware it is chosen from.
    pub choice: TranslationChoice,
    pub hardware: Arc<Hardware>,
    /// The saved verdict of the processor check, if there is one.
    pub cpu_check: Option<CpuCheck>,
    /// Run the processor check again even when a verdict was saved.
    pub force_calibration: bool,
    pub media: PathBuf,
    pub duration: f64,
    pub ffmpeg: PathBuf,
    pub dirs: Dirs,
    pub source: Source,
    /// Tells translations of different subtitle tracks of one file apart.
    pub source_tag: String,
    /// Target language code and its English name for the prompt.
    pub target: String,
    pub target_name: String,
    /// The playback position, as `f64` bits, kept up to date by the window.
    pub position: Arc<AtomicU64>,
    /// What the window keeps to stop the run.
    pub handle: Handle<P::Server>,
    /// Says when the generated text grows and whether it still can.
    pub feed: Arc<Feed>,
    /// Copy the finished subtitles next to the video (the setting when the run started).
    pub save_next_to_video: bool,
}

/// Whether a translation with `model` has something to download first (or no engine at all): the
/// answer a run that must not ask needs before it starts. Reads the disk.
pub fn parts_missing(models: &Path, model: TranslationModel) -> bool {
    EnginePlan::find(RuntimeKind::Llama, models)
        .is_none_or(|e| !missing_components(models, e.download, model.component()).is_empty())
}

/// Starts the thread of a translation. It always ends with [`TranslateEvent::Finished`], with its
/// server stopped, whatever happened in between. When the thread cannot start there is no event: the
/// caller gets the error.
pub fn spawn<P: Platform>(platform: Arc<P>, cfg: Config<P>) -> io::Result<()> {
    std::thread::Builder::new()
        .name("lanterna-translate".into())
        .spawn(move || {
            let run = Run {
                platform: &*platform,
                cfg: &cfg,
            };
            let outcome = run.to_end();
            run.send(TranslateEvent::Finished {
                session: cfg.session,
                outcome,
            });
        })
        .map(|_| ())
}

/// Held while a model file is verified and the old one is removed on its account, and while a model
/// is deleted: runs of different sessions never see one of them half done.
static MODEL_FILES: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Removes the old translation files only after `model` has been verified by SHA-256 (just
/// downloaded and still there, or checked on the disk here) and the run was not cancelled meanwhile.
/// Never trusts the size alone. Returns the bytes freed.
fn cleanup_legacy_if_verified(
    root: &Path,
    model: &Component,
    just_downloaded: bool,
    stop: &AtomicBool,
) -> u64 {
    if legacy_translation_files(root).is_empty() {
        return 0;
    }
    let _files = MODEL_FILES.lock().unwrap_or_else(|e| e.into_inner());
    let verified = if just_downloaded {
        model.main_file(root).is_file()
    } else {
        verify_component(root, model)
    };
    // Hashing takes long: a cancellation that came meanwhile leaves the old model where it is.
    cleanup_legacy(root, verified && !stop.load(Ordering::SeqCst))
}

/// Stops the running server and waits for it to exit before removing `model_file`, leaving the
/// engine untouched. True when the file is gone. A run that is cancelled meanwhile (its cancellation
/// may have emptied the slot already) deletes nothing.
fn delete_model_after_stopping_server<S: ManagedChild>(
    slot: &ServerSlot<S>,
    stop: &AtomicBool,
    model_file: &Path,
) -> bool {
    slot.stop_and_wait();
    let _files = MODEL_FILES.lock().unwrap_or_else(|e| e.into_inner());
    if stop.load(Ordering::SeqCst) {
        return false;
    }
    match std::fs::remove_file(model_file) {
        Ok(()) => {
            log::info!("translate: deleted slow model {}", model_file.display());
            true
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => true,
        Err(e) => {
            log::warn!("translate: could not delete {}: {e}", model_file.display());
            false
        }
    }
}

/// How a run ends when no plan fits: a lasting reason is a refusal that undoes an opt-in, a passing
/// one (little free memory right now) is only not-ready.
fn unavailable_outcome(why: Why) -> TOutcome {
    if why.is_temporary() {
        TOutcome::NotReady
    } else {
        TOutcome::Declined
    }
}

/// What the loop reports, as the event of the run `session`.
fn event_of(session: u64, event: TranslationEvent) -> TranslateEvent {
    match event {
        TranslationEvent::Phase(phase) => TranslateEvent::Phase {
            session,
            phase: match phase {
                TranslationPhase::Translating => TPhase::Translating,
                TranslationPhase::Waiting => TPhase::Waiting,
            },
        },
        TranslationEvent::Progress(percent) => TranslateEvent::Progress { session, percent },
        TranslationEvent::Covered(ranges) => TranslateEvent::Covered { session, ranges },
        TranslationEvent::Track(srt) => TranslateEvent::Track { session, srt },
    }
}

/// A run and the application it reports to.
struct Run<'a, P: Platform> {
    platform: &'a P,
    cfg: &'a Config<P>,
}

impl<P: Platform> Run<'_, P> {
    fn send(&self, event: TranslateEvent) {
        self.platform.send(SpeechEvent::Translate(event));
    }

    fn phase(&self, phase: TPhase) {
        self.send(TranslateEvent::Phase {
            session: self.cfg.session,
            phase,
        });
    }

    fn progress(&self, percent: u8) {
        self.send(TranslateEvent::Progress {
            session: self.cfg.session,
            percent,
        });
    }

    fn stopped(&self) -> bool {
        self.cfg.handle.stopped()
    }

    /// A question of this run: true when the user agreed. A silent run never asks.
    fn ask(&self, kind: AskKind, sentence: Sentence) -> bool {
        !self.cfg.silent
            && self.platform.ask(
                Ask {
                    session: self.cfg.session,
                    translation: true,
                    kind,
                    text: self.platform.text(sentence),
                },
                &self.cfg.handle.stop,
            )
    }

    /// Runs everything of a run on the calling thread, then stops the server.
    fn to_end(&self) -> TOutcome {
        let session = self.cfg.session;
        let outcome = guarded(
            "translate",
            session,
            TOutcome::Failed(TFail::Unknown),
            || self.run(),
        );
        self.cfg.handle.slot.kill();
        log::info!("translate: run {session} ended: {outcome:?}");
        outcome
    }

    fn run(&self) -> TOutcome {
        let cfg = self.cfg;
        self.phase(TPhase::Preparing);
        if self.stopped() {
            return TOutcome::Cancelled;
        }
        // A complete saved translation is served before the engine or the model are looked at: only new
        // translation work needs them.
        if !cfg.setup_only
            && !cfg.force_calibration
            && let Some((srt, true)) = lookup_translation(
                &cfg.dirs.subtitles,
                &cfg.media,
                &cfg.target,
                &cfg.source_tag,
                cfg.duration,
            )
        {
            // The copy next to the video may be missing: the setting was off when the translation was made,
            // or the file was moved. One that is there with the same text is left alone.
            let (media, target) = (&cfg.media, Some(cfg.target.as_str()));
            sidecar::save_complete(cfg.save_next_to_video, &srt, media, target);
            self.progress(100);
            self.send(TranslateEvent::Covered {
                session: cfg.session,
                ranges: vec![(0.0, cfg.duration)],
            });
            self.send(TranslateEvent::Track {
                session: cfg.session,
                srt,
            });
            return TOutcome::Complete;
        }
        let models = &cfg.dirs.models;
        let found = self.platform.engine(RuntimeKind::Llama, models);
        let Some(engine) = EnginePlan::of(found, models) else {
            self.ask(AskKind::Ok, Sentence::NoTranslationEngine);
            return TOutcome::Declined;
        };
        let saved_check = cfg.cpu_check.as_ref().filter(|_| !cfg.force_calibration);
        let capacity = capacity(&cfg.hardware, self.platform.available_ram(), saved_check);
        let Some(plan) = choose_translation(cfg.choice, &capacity, P::TRANSLATION_POLICY) else {
            let why = availability(TranslationModel::Light, &capacity, P::TRANSLATION_POLICY)
                .err()
                .unwrap_or(Why::TooSlow);
            self.ask(AskKind::Ok, Sentence::CannotTranslate { why, capacity });
            return unavailable_outcome(why);
        };
        if let Err(outcome) = self.install(&engine, plan.model.component()) {
            return outcome;
        }
        let overrides = DebugOverrides::from_env();
        let limit = Limit {
            secs: calibration_limit(&overrides),
            faked: overrides.fakes_verdict(),
        };
        let mut server = Server {
            run: self,
            exe: &engine.exe,
            plan,
            running: None,
        };
        self.finish(&mut server, capacity.cpu, limit)
    }

    /// Asks for and downloads what `model` needs, then lets the model of an earlier version go.
    fn install(&self, engine: &EnginePlan, model: &'static Component) -> Result<(), TOutcome> {
        let (models, stop) = (&self.cfg.dirs.models, &self.cfg.handle.stop);
        let missing = missing_components(models, engine.download, model);
        if !missing.is_empty() {
            // The window found everything installed a moment ago: this is not a refusal of the user.
            if self.cfg.silent {
                return Err(TOutcome::NotReady);
            }
            if missing.iter().any(|c| !c.is_pinned()) {
                return Err(TOutcome::Failed(TFail::Download(Fail::Unavailable)));
            }
            let agreed = self.ask(
                AskKind::Download,
                Sentence::ConfirmTranslation {
                    components: &missing,
                    folder: models,
                },
            );
            if self.stopped() {
                return Err(TOutcome::Cancelled);
            }
            if !agreed {
                return Err(TOutcome::Declined);
            }
            self.phase(TPhase::Downloading);
            // Each component tells the window as soon as it is on the disk, so that a cancellation
            // right after cannot leave a readiness kept by the window saying it is missing.
            download(
                self.platform,
                &missing,
                models,
                stop,
                |_, percent| self.progress(percent),
                |_| self.send(TranslateEvent::ModelsChanged),
            )?;
        }
        if self.stopped() {
            return Err(TOutcome::Cancelled);
        }
        let downloaded = missing.iter().any(|c| c.id == model.id);
        if cleanup_legacy_if_verified(models, model, downloaded, stop) > 0 {
            self.send(TranslateEvent::ModelsChanged);
        }
        Ok(())
    }

    /// Runs the processor check when the plan uses the processor and the verdict is not known yet (or
    /// a new check is forced), then translates with the server the check started.
    fn finish(&self, server: &mut Server<P>, cpu: CpuState, limit: Limit) -> TOutcome {
        if self.stopped() {
            return TOutcome::Cancelled;
        }
        let unknown = self.cfg.force_calibration || cpu == CpuState::Untested;
        if server.plan.placement == Placement::Cpu
            && unknown
            && let Err(outcome) = self.calibrate(server, limit)
        {
            return outcome;
        }
        if self.stopped() {
            TOutcome::Cancelled
        } else if self.cfg.setup_only {
            TOutcome::Complete
        } else {
            self.translate(server)
        }
    }

    /// Translates ten fixed lines on the processor and times it. A processor that is too slow ends
    /// the run (after offering to delete the model); one that passes keeps its server for the
    /// translation.
    fn calibrate(&self, server: &mut Server<P>, limit: Limit) -> Result<(), TOutcome> {
        let (cfg, model) = (self.cfg, server.plan.model);
        self.send(TranslateEvent::Calibrating {
            session: cfg.session,
        });
        let (client, _) = server.client().map_err(|failure| match failure {
            StartFailure::Cancelled => TOutcome::Cancelled,
            StartFailure::Failed => TOutcome::Failed(TFail::Engine),
        })?;
        let checked = run_cpu_calibration(&client, &cfg.target_name, limit.secs, &cfg.handle.stop);
        let outcome = match checked {
            CalibrationRun::Cancelled => return Err(TOutcome::Cancelled),
            CalibrationRun::Failed(e) => {
                log::warn!(
                    "translate: processor check aborted: {}",
                    describe_failure(&e)
                );
                let fail = TFail::Service(translate_failure(&e));
                return Err(TOutcome::Failed(fail));
            }
            CalibrationRun::Measured(outcome) => outcome,
        };
        // A verdict under a faked limit still counts for this session, but is not saved.
        let cpu = &cfg.hardware.cpu.name;
        self.send(TranslateEvent::Calibrated {
            session: cfg.session,
            check: to_save(outcome, cpu, model.id(), limit.secs, false),
            persist: !limit.faked,
        });
        match outcome {
            CalibrationOutcome::Passed(secs) => {
                log::info!(
                    "translate: processor check passed ({secs:.1} s <= {:.1} s)",
                    limit.secs
                );
                Ok(())
            }
            CalibrationOutcome::TooSlow(secs) => {
                log::info!(
                    "translate: processor check too slow ({secs:.1} s > {:.1} s)",
                    limit.secs
                );
                let file = model.component().main_file(&cfg.dirs.models);
                let size = std::fs::metadata(&file).map_or(model.component().size, |m| m.len());
                let delete = self.ask(
                    AskKind::DeleteKeep,
                    Sentence::TooSlow {
                        secs,
                        limit: limit.secs,
                        model_bytes: size,
                    },
                );
                if delete && !self.stopped() {
                    server.running = None;
                    let handle = &cfg.handle;
                    if delete_model_after_stopping_server(&handle.slot, &handle.stop, &file) {
                        self.send(TranslateEvent::ModelsChanged);
                    }
                }
                Err(TOutcome::TooSlow)
            }
            CalibrationOutcome::Aborted => Err(TOutcome::Cancelled),
        }
    }

    fn translate(&self, server: &mut Server<P>) -> TOutcome {
        let cfg = self.cfg;
        let config = TranslationConfig {
            subtitles_dir: &cfg.dirs.subtitles,
            media: &cfg.media,
            duration: cfg.duration,
            ffmpeg: &cfg.ffmpeg,
            source: match &cfg.source {
                Source::Generated { key } => TranslationSource::Generated { key },
                Source::Track(track) => TranslationSource::Track(track),
            },
            source_tag: &cfg.source_tag,
            target: &cfg.target,
            target_name: &cfg.target_name,
            position: &cfg.position,
            stop: &cfg.handle.stop,
            feed: &cfg.feed,
            save_next_to_video: cfg.save_next_to_video,
            stamp_model: Some(server.plan.model.id()),
            covered_after_progress: true,
        };
        run_translation(&config, server, |event| {
            self.send(event_of(cfg.session, event));
        })
        .into()
    }
}

/// How long the processor check may take.
#[derive(Debug, Clone, Copy)]
struct Limit {
    secs: f64,
    /// A debug override set it: the verdict is not a real one.
    faked: bool,
}

/// The `llama-server` of a run, started when a request needs it and started again when it died.
struct Server<'a, P: Platform> {
    run: &'a Run<'a, P>,
    exe: &'a Path,
    plan: Plan,
    /// The port of the running server and the key it asks for. One key per server: a restart gets a
    /// new one, and nothing else on the machine can use the port.
    running: Option<(u16, String)>,
}

impl<P: Platform> Server<'_, P> {
    fn start(&self) -> Result<(u16, String), StartFailure> {
        let cfg = self.run.cfg;
        self.run.phase(TPhase::Starting);
        let model = self.plan.model.component().main_file(&cfg.dirs.models);
        let threads = thread_count(cfg.hardware.cpu.logical as usize);
        let key = generate_api_key();
        let start = ServerStart {
            name: "llama-server",
            exe: self.exe,
            envs: &server_env(&cfg.hardware.gpu, self.plan.placement),
            data: &cfg.dirs.data,
            timeout: SERVER_READY_TIMEOUT,
        };
        let port = server::start(self.run.platform, &cfg.handle, &start, |port| {
            llama_args_with_key(&model, port, self.plan.placement, threads, Some(&key))
        })
        .map_err(|(failure, _)| failure)?;
        Ok((port, key))
    }
}

impl<P: Platform> TranslationRuntime for Server<'_, P> {
    fn client(&mut self) -> Result<(ChatClient, bool), StartFailure> {
        self.request_failed();
        let started = self.running.is_none();
        let (port, key) = match self.running.take() {
            Some(running) => running,
            None => self.start()?,
        };
        let address = format!("http://127.0.0.1:{port}");
        let mut client =
            ChatClient::new(Arc::new(LocalHttp), &address, self.plan.model.id()).with_api_key(&key);
        client.timeout = REQUEST_TIMEOUT;
        self.running = Some((port, key));
        Ok((client, started))
    }

    fn server_running(&self) -> bool {
        self.running.is_some()
    }

    fn stop_server(&mut self) {
        self.run.cfg.handle.slot.kill();
        self.running = None;
    }

    /// Forgets a server whose process is gone: the next request starts another.
    fn request_failed(&mut self) {
        if self.run.cfg.handle.slot.exited() {
            self.running = None;
        }
    }
}

#[cfg(test)]
mod tests;
