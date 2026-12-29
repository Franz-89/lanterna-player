//! Starts what a feature asks for that needs no window: the two runs, and the threads that look at the
//! disk and the hardware. Everything is answered with an event through the application's `Platform`,
//! also when a thread cannot start, so whoever asked never waits for an answer that does not come.

#[cfg(feature = "pinned-download")]
use std::path::{Path, PathBuf};
#[cfg(feature = "pinned-download")]
use std::sync::Arc;
#[cfg(feature = "pinned-download")]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(feature = "pinned-download")]
use super::cache::lookup_translation;
#[cfg(feature = "pinned-download")]
use super::catalog::{
    Component, ModelChoice, TranslationChoice, TranslationModel, missing_components, remove_all,
};
#[cfg(feature = "pinned-download")]
use super::coord::Feed;
#[cfg(feature = "pinned-download")]
use super::hardware::read_patiently;
#[cfg(feature = "pinned-download")]
use super::model_policy::{
    CpuState, DebugOverrides, Placement, Why, availability, capacity, choose_translation,
    effective_cpu_check,
};
#[cfg(feature = "pinned-download")]
use super::platform::{EnginePlan, Platform};
#[cfg(feature = "pinned-download")]
use super::request::{Caller, RecognitionRequest, TranslationLookup, TranslationRequest, Verdicts};
#[cfg(feature = "pinned-download")]
use super::run::{
    Dirs, Fail, Handle, Lookup, Outcome, SpeechEvent, TFail, TOutcome, TranslateEvent,
};
#[cfg(feature = "pinned-download")]
use super::runtime::RuntimeKind;
#[cfg(feature = "pinned-download")]
use super::srt;
#[cfg(feature = "pinned-download")]
use super::{translate_worker, worker};

/// What the local translation engine looks like on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    /// It cannot translate here at all (no engine to be had, or no model fits the hardware).
    pub unavailable: bool,
    /// It can start without a download: the engine and the model are installed and, on the
    /// processor, the processor check did not fail.
    pub ready: bool,
    /// The next run checks the processor first (processor path, no verdict yet).
    pub calibrates: bool,
    /// The graphics card is known for sure: without it "unavailable" may be wrong.
    pub definitive: bool,
    /// What makes it unavailable may be gone in a moment (little free memory).
    pub passing: bool,
}

/// The runs of one window: at most one recognition and one translation at a time.
#[cfg(feature = "pinned-download")]
pub struct Runner<P: Platform> {
    platform: Arc<P>,
    dirs: Dirs,
    /// Tells the translations that follow the recognized text when it grows.
    feed: Arc<Feed>,
    /// The playback position (`f64` bits) that the runs read.
    position: Arc<AtomicU64>,
    recognition: Option<Handle<P::Server>>,
    translation: Option<Handle<P::Server>>,
}

#[cfg(feature = "pinned-download")]
impl<P: Platform> Runner<P> {
    pub fn new(platform: Arc<P>, dirs: Dirs) -> Self {
        Runner {
            platform,
            dirs,
            feed: Arc::default(),
            position: Arc::default(),
            recognition: None,
            translation: None,
        }
    }

    pub fn dirs(&self) -> &Dirs {
        &self.dirs
    }

    pub(crate) fn platform(&self) -> &Arc<P> {
        &self.platform
    }

    /// The server slot of the recognition in progress.
    #[cfg(test)]
    pub(crate) fn recognition(&self) -> Option<&Handle<P::Server>> {
        self.recognition.as_ref()
    }

    /// The playback moved: the runs work ahead of it.
    pub fn moved_to(&self, position: f64) {
        self.position.store(position.to_bits(), Ordering::SeqCst);
    }

    /// Starts a recognition; one that is in progress ends.
    pub fn recognise(&mut self, request: RecognitionRequest, caller: Caller) {
        self.stop_recognition();
        let handle = Handle::new();
        self.recognition = Some(handle.clone());
        let session = request.session;
        let config = worker::Config {
            session,
            media: request.media,
            duration: request.duration,
            audio_index: request.audio_index,
            ffmpeg: self.platform.ffmpeg().unwrap_or_default(),
            dirs: self.dirs.clone(),
            choice: request.choice,
            turbo_rtf: request.turbo_rtf,
            language: request.language,
            max_line: request.max_line,
            variant: request.variant,
            position: Arc::clone(&self.position),
            handle,
            feed: Arc::clone(&self.feed),
            feed_run: self.feed.started(),
            caller,
        };
        if let Err(e) = worker::spawn(Arc::clone(&self.platform), config) {
            log::warn!("speech: cannot start the thread: {e}");
            self.platform.send(SpeechEvent::Finished {
                session,
                outcome: Outcome::Failed(Fail::Unknown),
            });
        }
    }

    /// Starts a translation; one that is in progress ends.
    pub fn translate(&mut self, request: TranslationRequest, caller: Caller) {
        self.stop_translation();
        let handle = Handle::new();
        self.translation = Some(handle.clone());
        let session = request.session;
        let config = translate_worker::Config {
            session,
            silent: request.silent,
            setup_only: request.setup_only,
            choice: request.choice,
            cpu_check: in_force(&request.verdicts),
            force_calibration: request.force_calibration,
            media: request.media,
            duration: request.duration,
            ffmpeg: self.platform.ffmpeg().unwrap_or_default(),
            dirs: self.dirs.clone(),
            source: request.source,
            source_tag: request.source_tag,
            target: request.target,
            target_name: request.target_name,
            position: Arc::clone(&self.position),
            handle,
            feed: Arc::clone(&self.feed),
            caller,
        };
        if let Err(e) = translate_worker::spawn(Arc::clone(&self.platform), config) {
            log::warn!("translate: cannot start the thread: {e}");
            let outcome = TOutcome::Failed(TFail::Unknown);
            let finished = TranslateEvent::Finished { session, outcome };
            self.platform.send(SpeechEvent::Translate(finished));
        }
    }

    /// What a recognition with these settings would download first, the engine before the model.
    /// Reads the disk and may load the graphics driver, on the calling thread.
    pub fn recognition_downloads(
        &self,
        choice: ModelChoice,
        turbo_rtf: Option<f64>,
    ) -> Vec<&'static Component> {
        worker::RecognitionPlan::of(&*self.platform, &self.dirs.models, choice, turbo_rtf)
            .map_or_else(Vec::new, |plan| plan.missing)
    }

    /// What a translation with these settings would download first; nothing where it cannot run.
    /// Reads as [`Runner::recognition_downloads`] does.
    pub fn translation_downloads(
        &self,
        choice: TranslationChoice,
        verdicts: &Verdicts,
    ) -> Vec<&'static Component> {
        look_at_engine(&*self.platform, &self.dirs.models, choice, verdicts).1
    }

    /// Never waits; the run says when it has ended.
    pub fn stop_recognition(&mut self) {
        stop(self.recognition.take());
    }

    pub fn stop_translation(&mut self) {
        stop(self.translation.take());
    }

    /// Looks for recognized text from before; answered with [`SpeechEvent::Cached`].
    pub fn look_up(&self, lookup: Lookup) {
        let subtitles = self.dirs.subtitles.clone();
        let missed = SpeechEvent::Cached {
            srt: None,
            language: None,
            file: lookup.file,
            audio_index: lookup.audio_index,
            spoken: lookup.spoken.clone(),
            percent: 0,
            complete: false,
        };
        self.answer("cache", missed, move |_| {
            worker::look_up(&subtitles, lookup)
        });
    }

    /// Reads the lines of a saved text; answered with [`SpeechEvent::Cues`].
    pub fn read_cues(&self, request: u64, srt: PathBuf) {
        let missed = SpeechEvent::Cues {
            request,
            srt: srt.clone(),
            cues: Vec::new(),
        };
        self.answer("cues", missed, move |_| {
            let cues = std::fs::read(&srt).map_or_else(
                |e| {
                    log::warn!("speech: cannot read {}: {e}", srt.display());
                    Vec::new()
                },
                |text| srt::parse(&String::from_utf8_lossy(&text)),
            );
            SpeechEvent::Cues { request, srt, cues }
        });
    }

    /// Looks for a saved translation; answered with [`TranslateEvent::Cached`].
    pub fn look_up_translation(&self, lookup: TranslationLookup) {
        look_up_translation(&self.platform, self.dirs.subtitles.clone(), lookup);
    }

    /// Answered with [`TranslateEvent::Hardware`].
    pub fn read_hardware(&self) {
        let platform = Arc::clone(&self.platform);
        let read = move || {
            let reading = read_patiently(|| false, || platform.hardware());
            platform.send(SpeechEvent::Translate(TranslateEvent::Hardware {
                hardware: reading.hardware,
                definitive: reading.definitive,
            }));
        };
        // Only the settings show it, and nothing waits for it.
        if let Err(e) = thread("hardware", read) {
            log::warn!("speech: cannot start the hardware thread: {e}");
        }
    }

    /// Answered with [`TranslateEvent::Local`].
    pub fn probe_engine(&self, request: u64, choice: TranslationChoice, verdicts: Verdicts) {
        let models = self.dirs.models.clone();
        let answer = move |local| SpeechEvent::Translate(TranslateEvent::Local { request, local });
        // Not known: nothing starts by itself, and a run the user asks for finds out.
        let unknown = Local {
            unavailable: false,
            ready: false,
            calibrates: false,
            definitive: false,
            passing: false,
        };
        self.answer("engine", answer(unknown), move |platform| {
            answer(local_engine(platform, &models, choice, &verdicts))
        });
    }

    /// Stops what still runs, waits for the servers and deletes the models; answered with
    /// [`SpeechEvent::ModelsDeleted`].
    pub fn delete_models(&mut self) {
        // A server that still runs has a model open: it is waited for before the files go.
        let runs = [self.recognition.take(), self.translation.take()];
        let root = self.dirs.models.clone();
        let failed = SpeechEvent::ModelsDeleted(false);
        self.answer("delete", failed, move |_| {
            for run in runs.into_iter().flatten() {
                run.stop.store(true, Ordering::SeqCst);
                run.slot.stop_and_wait();
            }
            let removed = remove_all(&root);
            if let Err(e) = &removed {
                log::warn!("speech: cannot delete {}: {e}", root.display());
            }
            SpeechEvent::ModelsDeleted(removed.is_ok())
        });
    }

    /// Sends what `work` finds; `missed` when the thread cannot start.
    fn answer(
        &self,
        name: &str,
        missed: SpeechEvent,
        work: impl FnOnce(&P) -> SpeechEvent + Send + 'static,
    ) {
        answer(&self.platform, name, missed, work);
    }
}

#[cfg(feature = "pinned-download")]
fn stop<S: super::process::ManagedChild>(run: Option<Handle<S>>) {
    if let Some(run) = run {
        run.cancel();
    }
}

#[cfg(feature = "pinned-download")]
fn thread(name: &str, work: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name(format!("lanterna-speech-{name}"))
        .spawn(work)
        .map(|_| ())
}

#[cfg(feature = "pinned-download")]
fn answer<P: Platform>(
    platform: &Arc<P>,
    name: &str,
    missed: SpeechEvent,
    work: impl FnOnce(&P) -> SpeechEvent + Send + 'static,
) {
    let sender = Arc::clone(platform);
    if let Err(e) = thread(name, move || sender.send(work(&sender))) {
        log::warn!("speech: cannot start the {name} thread: {e}");
        platform.send(missed);
    }
}

/// [`Runner::look_up_translation`] for who has no runner at hand.
#[cfg(feature = "pinned-download")]
pub(crate) fn look_up_translation<P: Platform>(
    platform: &Arc<P>,
    subtitles: PathBuf,
    lookup: TranslationLookup,
) {
    let request = lookup.request;
    let missed = SpeechEvent::Translate(TranslateEvent::LookupAbandoned { request });
    answer(platform, "saved", missed, move |_| {
        let found = lookup_translation(
            &subtitles,
            Path::new(&lookup.path),
            &lookup.target,
            &lookup.source_tag,
            lookup.duration,
        );
        let complete = found.as_ref().is_some_and(|(_, complete)| *complete);
        SpeechEvent::Translate(TranslateEvent::Cached {
            request,
            target: lookup.target,
            srt: found.map(|(srt, _)| srt),
            complete,
        })
    });
}

/// The verdict of the processor check that counts.
#[cfg(feature = "pinned-download")]
fn in_force(verdicts: &Verdicts) -> Option<super::CpuCheck> {
    let overrides = DebugOverrides::from_env();
    effective_cpu_check(
        &overrides,
        verdicts.saved.as_ref(),
        verdicts.session.as_ref(),
    )
    .cloned()
}

#[cfg(feature = "pinned-download")]
fn local_engine<P: Platform>(
    platform: &P,
    models: &Path,
    choice: TranslationChoice,
    verdicts: &Verdicts,
) -> Local {
    look_at_engine(platform, models, choice, verdicts).0
}

/// What the local engine looks like, and what it lacks: from the hardware and the memory free now,
/// the model the user chose, where the engine comes from and what is installed. Reads the disk and
/// may load the graphics driver.
#[cfg(feature = "pinned-download")]
fn look_at_engine<P: Platform>(
    platform: &P,
    models: &Path,
    choice: TranslationChoice,
    verdicts: &Verdicts,
) -> (Local, Vec<&'static Component>) {
    let reading = read_patiently(|| false, || platform.hardware());
    let verdict = in_force(verdicts);
    let capacity = capacity(
        &reading.hardware,
        platform.available_ram(),
        verdict.as_ref(),
    );
    let engine = EnginePlan::of(platform.engine(RuntimeKind::Llama, models), models);
    let policy = P::TRANSLATION_POLICY;
    let plan = choose_translation(choice, &capacity, policy);
    let why = availability(TranslationModel::Light, &capacity, policy).err();
    let definitive = reading.definitive;
    let (Some(engine), Some(plan)) = (engine, plan) else {
        let local = Local {
            unavailable: true,
            ready: false,
            calibrates: false,
            definitive,
            passing: plan.is_none() && why.is_some_and(Why::is_temporary),
        };
        return (local, Vec::new());
    };
    let missing = missing_components(models, engine.download, plan.model.component());
    let on_cpu = plan.placement == Placement::Cpu;
    let local = Local {
        unavailable: false,
        ready: missing.is_empty(),
        calibrates: on_cpu && capacity.cpu == CpuState::Untested,
        definitive,
        passing: false,
    };
    (local, missing)
}

#[cfg(all(test, feature = "pinned-download"))]
mod tests;
