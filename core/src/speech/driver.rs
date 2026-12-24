//! Carries out what the [`super::controller`] asks for that needs no window: the two runs, the threads
//! that look at the disk and the hardware, and the commands for the player, which the application only
//! queues. Everything is answered with an event through the application's [`Platform::send`], also when
//! a thread cannot start, so the controller never waits for an answer that does not come.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::auto_translate::Local;
use super::cache::lookup_translation;
use super::catalog::{TranslationChoice, TranslationModel, missing_components, remove_all};
use super::controller::{
    GenerationRequest, PlayerWork, TrackTitle, TranslationLookup, TranslationRequest, Verdicts,
    Work,
};
use super::coord::Feed;
use super::events::file_session;
use super::hardware::read_patiently;
use super::model_policy::{
    CpuState, DebugOverrides, Placement, Why, availability, capacity, choose_translation,
    effective_cpu_check,
};
use super::platform::{EnginePlan, Platform};
use super::run::{Dirs, Fail, Handle, Outcome, SpeechEvent, TFail, TOutcome, TranslateEvent};
use super::runtime::RuntimeKind;
use super::source::resolve_track_source;
use super::{translate_worker, worker};
use crate::Player;

pub struct Driver<P: Platform> {
    platform: Arc<P>,
    dirs: Dirs,
    /// Tells the translations that follow the generated text when it grows.
    feed: Arc<Feed>,
    /// The playback position (`f64` bits) that the runs read.
    position: Arc<AtomicU64>,
    generation: Option<Handle<P::Server>>,
    translation: Option<Handle<P::Server>>,
}

impl<P: Platform> Driver<P> {
    pub fn new(platform: Arc<P>, dirs: Dirs) -> Driver<P> {
        Driver {
            platform,
            dirs,
            feed: Arc::default(),
            position: Arc::default(),
            generation: None,
            translation: None,
        }
    }

    pub fn dirs(&self) -> &Dirs {
        &self.dirs
    }

    /// The playback moved: the runs work ahead of it.
    pub fn moved_to(&self, position: f64) {
        self.position.store(position.to_bits(), Ordering::SeqCst);
    }

    /// Does `work`, or starts the thread that does it. Never blocks.
    pub fn work(&mut self, work: Work) {
        match work {
            Work::Generate(request) => self.generate(request),
            Work::Translate(request) => self.translate(request),
            Work::StopGeneration => stop(self.generation.take()),
            Work::StopTranslation => stop(self.translation.take()),
            Work::DeleteModels => self.delete_models(),
            Work::LookUp(lookup) => {
                let subtitles = self.dirs.subtitles.clone();
                let missed = SpeechEvent::Cached {
                    srt: None,
                    language: None,
                    file: lookup.file,
                    audio_index: lookup.audio_index,
                    spoken: lookup.spoken.clone(),
                };
                self.answer("cache", missed, move |_| {
                    worker::look_up(&subtitles, lookup)
                });
            }
            Work::LookUpTranslation(lookup) => {
                look_up_translation(&self.platform, self.dirs.subtitles.clone(), lookup)
            }
            Work::ReadHardware => {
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
            Work::ProbeEngine {
                request,
                choice,
                verdicts,
            } => {
                let models = self.dirs.models.clone();
                let answer =
                    move |local| SpeechEvent::Translate(TranslateEvent::Local { request, local });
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
        }
    }

    /// A command for the queue of the player.
    pub fn job(&self, work: PlayerWork) -> PlayerJob<P> {
        PlayerJob {
            platform: Arc::clone(&self.platform),
            subtitles: self.dirs.subtitles.clone(),
            work: Some(work),
        }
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

    fn generate(&mut self, request: GenerationRequest) {
        stop(self.generation.take());
        let handle = Handle::new();
        self.generation = Some(handle.clone());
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
            position: Arc::clone(&self.position),
            handle,
            feed: Arc::clone(&self.feed),
            feed_run: self.feed.started(),
            save_next_to_video: request.save_next_to_video,
        };
        if let Err(e) = worker::spawn(Arc::clone(&self.platform), config) {
            log::warn!("speech: cannot start the thread: {e}");
            self.platform.send(SpeechEvent::Finished {
                session,
                outcome: Outcome::Failed(Fail::Unknown),
            });
        }
    }

    fn translate(&mut self, request: TranslationRequest) {
        stop(self.translation.take());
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
            save_next_to_video: request.save_next_to_video,
        };
        if let Err(e) = translate_worker::spawn(Arc::clone(&self.platform), config) {
            log::warn!("translate: cannot start the thread: {e}");
            let outcome = TOutcome::Failed(TFail::Unknown);
            let finished = TranslateEvent::Finished { session, outcome };
            self.platform.send(SpeechEvent::Translate(finished));
        }
    }

    /// A server that still runs has a model open: it is waited for before the files go.
    fn delete_models(&mut self) {
        let runs = [self.generation.take(), self.translation.take()];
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
}

fn stop<S: super::process::ManagedChild>(run: Option<Handle<S>>) {
    if let Some(run) = run {
        run.cancel();
    }
}

fn thread(name: &str, work: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name(format!("lanterna-speech-{name}"))
        .spawn(work)
        .map(|_| ())
}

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

fn look_up_translation<P: Platform>(
    platform: &Arc<P>,
    subtitles: std::path::PathBuf,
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
fn in_force(verdicts: &Verdicts) -> Option<super::CpuCheck> {
    let overrides = DebugOverrides::from_env();
    effective_cpu_check(
        &overrides,
        verdicts.saved.as_ref(),
        verdicts.session.as_ref(),
    )
    .cloned()
}

/// What the local engine looks like: from the hardware and the memory free now, the model the user
/// chose, where the engine comes from and what is installed. Reads the disk and may load the graphics
/// driver.
fn local_engine<P: Platform>(
    platform: &P,
    models: &Path,
    choice: TranslationChoice,
    verdicts: &Verdicts,
) -> Local {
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
        return Local {
            unavailable: true,
            ready: false,
            calibrates: false,
            definitive,
            passing: plan.is_none() && why.is_some_and(Why::is_temporary),
        };
    };
    let missing = missing_components(models, engine.download, plan.model.component());
    let on_cpu = plan.placement == Placement::Cpu;
    Local {
        unavailable: false,
        ready: missing.is_empty(),
        calibrates: on_cpu && capacity.cpu == CpuState::Untested,
        definitive,
        passing: false,
    }
}

/// A command for the player. The application runs it where its player commands run, in order; one that
/// is dropped instead is answered all the same.
pub struct PlayerJob<P: Platform> {
    platform: Arc<P>,
    subtitles: std::path::PathBuf,
    work: Option<PlayerWork>,
}

impl<P: Platform> PlayerJob<P> {
    /// Runs the command. `title` words the one of [`PlayerWork::title`].
    pub fn run(mut self, player: &Player, title: &str) {
        let Some(work) = self.work.take() else {
            return;
        };
        match work {
            PlayerWork::Swap { file, .. }
            | PlayerWork::FindSource { file, .. }
            | PlayerWork::FindSaved { file, .. }
                if file != file_session() =>
            {
                // Another file was asked for since: an answer would not count.
            }
            // The player went to another file by itself, and will say so: the number of the track is
            // one of that file.
            PlayerWork::FindSource { path, .. } if !player.plays(&path) => {}
            PlayerWork::FindSaved { lookup, .. } if !player.plays(&lookup.path) => {}
            PlayerWork::Swap {
                file,
                title: what,
                remove,
                add,
                select,
                unless,
            } => {
                let text = |p: &Path| p.to_string_lossy().into_owned();
                let add = text(&add);
                let mut gone: Vec<String> = remove.iter().map(|p| text(p)).collect();
                gone.push(add.clone());
                let select = select && !unless.is_some_and(|chose| chose.get());
                let added = player.replace_external_subtitle(&gone, &add, title, select);
                if let Err(e) = &added {
                    log::warn!("speech: cannot add the subtitles: {e}");
                }
                self.platform
                    .send(added_event(&what, file, added.ok().flatten()));
            }
            PlayerWork::FindSource {
                file,
                session,
                track,
                ..
            } => {
                let source = resolve_track_source(player, track);
                self.platform
                    .send(SpeechEvent::Translate(TranslateEvent::Source {
                        session,
                        file,
                        source,
                    }));
            }
            PlayerWork::FindSaved {
                track, mut lookup, ..
            } => match resolve_track_source(player, track) {
                Ok((_, tag)) => {
                    lookup.source_tag = tag;
                    look_up_translation(&self.platform, self.subtitles.clone(), lookup);
                }
                Err(_) => {
                    // A track that cannot be read has no translation either.
                    self.platform
                        .send(SpeechEvent::Translate(TranslateEvent::Cached {
                            request: lookup.request,
                            target: lookup.target,
                            srt: None,
                            complete: false,
                        }));
                }
            },
            PlayerWork::ShowSubtitles(visible) => {
                if let Err(e) = player.set_subtitle_visibility(visible) {
                    log::warn!("translate: cannot change the subtitle visibility: {e}");
                }
            }
        }
    }
}

impl<P: Platform> Drop for PlayerJob<P> {
    fn drop(&mut self) {
        let answer = match self.work.take() {
            None | Some(PlayerWork::ShowSubtitles(_)) => return,
            Some(PlayerWork::Swap { file, title, .. }) => added_event(&title, file, None),
            Some(PlayerWork::FindSource { file, session, .. }) => {
                SpeechEvent::Translate(TranslateEvent::Source {
                    session,
                    file,
                    source: Err("the player dropped the command".into()),
                })
            }
            Some(PlayerWork::FindSaved { lookup, .. }) => {
                SpeechEvent::Translate(TranslateEvent::LookupAbandoned {
                    request: lookup.request,
                })
            }
        };
        self.platform.send(answer);
    }
}

fn added_event(title: &TrackTitle, file: u64, id: Option<i64>) -> SpeechEvent {
    match title {
        TrackTitle::Generated(_) => SpeechEvent::TrackAdded { file, id },
        TrackTitle::Translated(_) => {
            SpeechEvent::Translate(TranslateEvent::TrackAdded { file, id })
        }
    }
}

#[cfg(test)]
mod tests;
