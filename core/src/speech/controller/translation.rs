//! The translation in progress, whoever asked for it, and the one that goes on by itself when the
//! generated text it had caught up with grows.

use super::automatic::Ending;
use super::*;
use crate::speech::hardware::Reading;
use crate::speech::lang;
use crate::speech::run::TOutcome;

/// A translation in progress.
#[derive(Debug)]
pub(super) struct Translation {
    pub session: u64,
    pub phase: TPhase,
    pub percent: u8,
    /// The processor is being measured (the settings row says so).
    pub calibrating: bool,
    how: Start,
    target: String,
    /// The player has not said yet which stream the subtitle is.
    waiting: bool,
    /// How its next text is selected.
    select: Select,
}

/// How a translation is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Start {
    /// What is translated; `None` only gets the engine and the model ready.
    pub source: Option<Shown>,
    /// It never asks and never tells: a start by the option, when everything is there.
    pub silent: bool,
    /// The user asked for it, and is told that it begins.
    pub announced: bool,
    /// Measures the processor again even if a verdict was saved.
    pub measure: bool,
}

/// A translation that caught up with generated text that is not being generated now: it starts again
/// by itself when that entry grows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Follow {
    path: String,
    key: String,
    target: String,
    /// The run was an automatic one: it goes on only while that is still wanted.
    automatic: bool,
}

impl Follow {
    /// A load of the same file keeps what the user asked for by hand; the automatic translation
    /// decides anew.
    pub fn goes_on_with(&self, path: Option<&str>) -> bool {
        !self.automatic && path == Some(self.path.as_str())
    }
}

impl Translation {
    pub fn setup_only(&self) -> bool {
        self.how.source.is_none()
    }

    pub fn silent(&self) -> bool {
        self.how.silent
    }
}

impl Controller {
    pub(super) fn toggle_translation(&mut self, a: &mut Actions) {
        if self.translation.is_some() {
            self.end_translation(true, a);
            return;
        }
        if self.loading || self.translate_avail() != TranslateAvail::Ready {
            return;
        }
        let Some(source) = self.shown() else {
            return;
        };
        self.start_by_hand(source, self.target(), Select::Yes, a);
    }

    /// The user asks for a translation: the offer to translate is moot.
    fn start_by_hand(&mut self, source: Shown, target: String, select: Select, a: &mut Actions) {
        self.withdraw_question(false, a);
        let how = Start {
            source: Some(source),
            silent: false,
            announced: true,
            measure: false,
        };
        self.begin_translation(how, target, a);
        if let Some(run) = self.translation.as_mut() {
            run.select = select;
        }
    }

    /// The button of the processor check. It needs no file.
    pub(super) fn check_processor(&mut self, a: &mut Actions) {
        if self.translation.is_some() {
            return;
        }
        let how = Start {
            source: None,
            silent: false,
            announced: false,
            measure: true,
        };
        self.begin_translation(how, self.target(), a);
    }

    /// Starts a translation; gives its session when it is under way. The latest start wins: one still
    /// in progress ends.
    pub(super) fn begin_translation(
        &mut self,
        how: Start,
        target: String,
        a: &mut Actions,
    ) -> Option<u64> {
        if self.deleting != Deleting::No {
            a.push(Action::Notice(Notice::ModelsBusy));
            return None;
        }
        lang::english_name(&target)?;
        if self.media.is_none() && how.source.is_some() {
            return None;
        }
        self.end_translation(false, a);
        let session = self.next_session;
        self.next_session += 1;
        if how.source.is_some() {
            self.follow = None;
        }
        if how.announced {
            a.push(Action::Notice(Notice::TranslationStarting));
        }
        let source = how.source.clone();
        self.translation = Some(Translation {
            session,
            phase: TPhase::Preparing,
            percent: 0,
            calibrating: false,
            how,
            target,
            waiting: matches!(source, Some(Shown::Track(_))),
            select: Select::New,
        });
        match source {
            // An external or embedded track: the player says which stream it is, then it starts.
            Some(Shown::Track(_)) => self.find_source(a),
            // The generated track is followed as it grows. What tells the translations of a file apart
            // is the cache entry of the text itself, so that another spoken language or audio track
            // makes another translation.
            Some(Shown::Generated(key)) => {
                let source = Source::Generated { key: key.clone() };
                self.launch(source, key, a);
            }
            None => self.launch(Source::Generated { key: String::new() }, String::new(), a),
        }
        Some(session)
    }

    /// Asks the player which stream the subtitle of the run is, if the run still waits to know. The
    /// question goes with a file load, so it is asked again when another file was asked for in vain.
    pub(super) fn find_source(&self, a: &mut Actions) {
        let (Some(run), Some(media)) = (&self.translation, &self.media) else {
            return;
        };
        if let (true, Some(Shown::Track(track))) = (run.waiting, &run.how.source) {
            a.push(Action::Player(PlayerWork::FindSource {
                file: self.file,
                session: run.session,
                path: media.path.clone(),
                track: *track,
            }));
        }
    }

    /// Starts the thread of the translation in progress.
    fn launch(&mut self, source: Source, source_tag: String, a: &mut Actions) {
        let verdicts = self.verdicts();
        let Some(run) = self.translation.as_mut() else {
            return;
        };
        run.waiting = false;
        let (path, duration) = match &self.media {
            Some(media) => (media.path.as_str(), media.duration),
            None => ("", 0.0),
        };
        a.push(Action::Work(Work::Translate(TranslationRequest {
            session: run.session,
            silent: run.how.silent,
            setup_only: run.setup_only(),
            force_calibration: run.how.measure,
            choice: self.settings.translation_choice,
            verdicts,
            media: PathBuf::from(path),
            duration,
            source,
            source_tag,
            target: run.target.clone(),
            target_name: lang::english_name(&run.target)
                .unwrap_or_default()
                .to_string(),
            save_next_to_video: self.settings.save_subtitles_next_to_video && !run.setup_only(),
        })));
    }

    /// Ends the translation in progress. `told`: the user stopped it, which is a choice about the
    /// subtitles of this file, and is told so.
    pub(super) fn end_translation(&mut self, told: bool, a: &mut Actions) {
        if told {
            self.follow = None;
        }
        let Some(run) = self.translation.take() else {
            return;
        };
        a.push(Action::Work(Work::StopTranslation));
        if run.calibrating {
            a.push(Action::RefreshSettings);
        }
        if told {
            self.user_took_over(true, a);
        }
        let ending = Ending {
            outcome: TOutcome::Cancelled,
            silent: run.silent(),
            stopped: told,
        };
        self.automatic_ended(run.session, ending, a);
        if told {
            a.push(Action::Notice(match run.phase {
                TPhase::Downloading => Notice::DownloadCancelled,
                _ => Notice::TranslationStopped,
            }));
        }
    }

    /// The generation added text: a translation that had caught up with it goes on.
    pub(super) fn text_grew(&mut self, a: &mut Actions) {
        if self.translation.is_some() || self.casting || self.loading {
            return;
        }
        let key = self.generated_key();
        let Some(follow) = self.follow.take_if(|f| Some(&f.key) == key.as_ref()) else {
            return;
        };
        let source = Shown::Generated(follow.key.clone());
        if !follow.automatic {
            self.start_by_hand(source, follow.target, Select::New, a);
        } else if self.still_wanted() {
            if self.auto.engine.ready() {
                self.start_automatic(Some(source), follow.target, a);
            } else {
                // The next text looks at the engine again.
                self.follow = Some(follow);
                self.probe_engine(a);
            }
        }
    }

    pub(super) fn read_hardware(&mut self, a: &mut Actions) {
        if !self.hardware_reading && !self.hardware_definitive {
            self.hardware_reading = true;
            a.push(Action::Work(Work::ReadHardware));
        }
    }

    pub(super) fn translate_event(&mut self, event: TranslateEvent, a: &mut Actions) -> Told {
        let current = self.translation.as_ref().map(|t| t.session);
        match event {
            TranslateEvent::Source { session, .. }
            | TranslateEvent::Phase { session, .. }
            | TranslateEvent::Progress { session, .. }
            | TranslateEvent::Track { session, .. }
            | TranslateEvent::Finished { session, .. }
            | TranslateEvent::Covered { session, .. }
            | TranslateEvent::Calibrating { session }
            | TranslateEvent::Calibrated { session, .. }
                if current != Some(session) => {}
            // Of a question that is asked again for the load that is current, or answered already.
            TranslateEvent::Source { file, .. }
                if file != self.file || !self.translation.as_ref().is_some_and(|t| t.waiting) => {}
            TranslateEvent::Source { source, .. } => match source {
                Ok((source, tag)) => self.launch(Source::Track(source), tag, a),
                Err(why) => {
                    log::warn!("translate: {why}");
                    self.translation_finished(TOutcome::Failed(TFail::Source), a);
                }
            },
            TranslateEvent::Phase { session, phase } => {
                if let Some(run) = self.translation.as_mut() {
                    if matches!(phase, TPhase::Preparing | TPhase::Downloading) {
                        run.percent = 0;
                    }
                    run.phase = phase;
                }
                self.automatic_phase(session, phase, a);
            }
            TranslateEvent::Progress { percent, .. } => {
                if let Some(run) = self.translation.as_mut() {
                    run.percent = percent;
                    if run.phase == TPhase::Downloading {
                        a.push(Action::Notice(Notice::TranslationDownloading(percent)));
                    }
                }
                return Told::Progress;
            }
            TranslateEvent::Covered { session, ranges } => {
                self.auto.covered(session, ranges);
                return Told::Progress;
            }
            TranslateEvent::Track { session, srt } => {
                let select = self.auto.track_produced(session);
                let by_hand = !self.auto.runs(session);
                let Some(run) = self.translation.as_mut() else {
                    return Told::Change;
                };
                let select = match select {
                    true => std::mem::replace(&mut run.select, Select::New),
                    false => Select::No,
                };
                if let Some(original) = run.how.source.clone() {
                    let target = run.target.clone();
                    self.show_translated(
                        srt,
                        Translated {
                            target,
                            original,
                            by_hand,
                        },
                        select,
                        a,
                    );
                }
            }
            TranslateEvent::Finished { outcome, .. } => self.translation_finished(outcome, a),
            TranslateEvent::TrackAdded { file, .. } if file != self.file => {}
            TranslateEvent::TrackAdded { id, .. } => {
                let again = self.translated.answered(id);
                self.translation_added(id, a);
                if let Some(files) = again {
                    self.swap_translated(files, a);
                }
            }
            TranslateEvent::Calibrating { .. } => {
                if let Some(run) = self.translation.as_mut() {
                    run.calibrating = true;
                }
                a.push(Action::RefreshSettings);
            }
            // A verdict measured under a debug override counts for this session only.
            TranslateEvent::Calibrated { check, persist, .. } => {
                if let Some(run) = self.translation.as_mut() {
                    run.calibrating = false;
                }
                match check {
                    Some(check) if persist => self.save(Change::CpuCheck(check), a),
                    Some(check) => self.session_check = Some(check),
                    None => {}
                }
                self.auto.engine.refresh();
                a.push(Action::RefreshSettings);
            }
            TranslateEvent::ModelsChanged => {
                self.auto.engine.refresh();
                a.push(Action::RefreshSettings);
            }
            TranslateEvent::Hardware {
                hardware,
                definitive,
            } => {
                self.hardware_read(
                    Reading {
                        hardware,
                        definitive,
                    },
                    a,
                );
            }
            TranslateEvent::Local { request, local } => self.auto.engine.found(request, local),
            TranslateEvent::Cached {
                request,
                target,
                srt,
                complete,
                ..
            } => self.saved_translation_found(request, target, srt, complete, a),
            TranslateEvent::LookupAbandoned { request } => self.auto.lookup_abandoned(request),
            TranslateEvent::Answered { id, yes, never } => {
                self.question_answered(id, yes, never, a);
            }
            // The keyring is the application's.
            TranslateEvent::CredentialsCleaned => {}
        }
        Told::Change
    }

    fn hardware_read(&mut self, reading: Reading, a: &mut Actions) {
        self.hardware_reading = false;
        self.hardware = Some(reading.hardware);
        self.hardware_definitive = reading.definitive;
        a.push(Action::RefreshSettings);
    }

    fn translation_finished(&mut self, outcome: TOutcome, a: &mut Actions) {
        let Some(run) = self.translation.take() else {
            return;
        };
        let ending = Ending {
            outcome,
            silent: run.silent(),
            stopped: false,
        };
        let automatic = self.automatic_ended(run.session, ending, a);
        if run.setup_only() || run.calibrating {
            a.push(Action::RefreshSettings);
        }
        match outcome {
            TOutcome::Complete if run.setup_only() => {}
            TOutcome::Complete => a.push(Action::Notice(Notice::TranslationDone)),
            // Caught up with generated text that is not growing: starts again when it does.
            TOutcome::UpTo => {
                if let (Some(Shown::Generated(key)), Some(media)) = (run.how.source, &self.media) {
                    self.follow = Some(Follow {
                        path: media.path.clone(),
                        key,
                        target: run.target,
                        automatic,
                    });
                }
            }
            TOutcome::Failed(fail) => a.push(Action::Notice(Notice::TranslationFailed(fail))),
            TOutcome::Cancelled | TOutcome::Declined | TOutcome::NotReady | TOutcome::TooSlow => {}
        }
    }

    pub(super) fn show_translated(
        &mut self,
        srt: PathBuf,
        entry: Translated,
        select: Select,
        a: &mut Actions,
    ) {
        if let Some(files) = self.translated.show(srt, entry, select, self.loading) {
            self.swap_translated(files, a);
        }
    }

    pub(super) fn swap_translated(&self, files: SwapFiles, a: &mut Actions) {
        let target = self.translated.latest().map(|e| e.target.clone());
        // A choice made by hand meanwhile wins over the selection of an automatic run.
        let automatic = self.translated.latest().is_some_and(|e| !e.by_hand);
        let unless = (files.select && automatic).then(|| self.auto.user_chose());
        let title = TrackTitle::Translated(target.unwrap_or_default());
        a.push(self.swap(title, files, unless));
    }
}
