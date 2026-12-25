//! The translation of the text of the entry: the saved one that is looked for, the run the user asks
//! for, and the one that goes on by itself when the text it had caught up with grows.

use super::*;
use crate::speech::request::{TranslationLookup, TranslationRequest, Verdicts};
use crate::speech::run::{Source, TFail, TOutcome, TPhase, TranslateEvent};

/// A translation in progress.
#[derive(Debug)]
pub(super) struct Run {
    pub session: u64,
    pub phase: TPhase,
    pub percent: u8,
    target: String,
}

/// What is known of the translation of the entry into the target.
#[derive(Debug, Default)]
pub(super) struct Translated {
    pub text: Text,
    /// How the last run ended, when none runs.
    end: Option<End>,
    /// The saved translation was looked for, or a run has made the lookup moot.
    looked: bool,
    /// The number of the lookup under way.
    looking_up: Option<u64>,
    /// How far the run that caught up with the text had got.
    percent: u8,
    /// A language was chosen and waits for the lookup of what is saved for it.
    pub(super) wanted: bool,
}

#[derive(Debug, Clone, Copy)]
enum End {
    Complete,
    Failed(TFail),
}

impl Controller {
    pub fn translation(&self) -> Translation {
        if self.media.is_none() {
            return Translation::None;
        }
        if let Some(run) = &self.translating {
            return Translation::Working {
                phase: run.phase,
                percent: run.percent,
            };
        }
        if self.translated.wanted {
            return Translation::Working {
                phase: TPhase::Preparing,
                percent: 0,
            };
        }
        if self.following() {
            return Translation::Working {
                phase: TPhase::Waiting,
                percent: self.translated.percent,
            };
        }
        match self.translated.end {
            Some(End::Complete) => Translation::Ready,
            Some(End::Failed(fail)) => Translation::Failed(fail),
            None if self.translated.text.srt.is_some() => Translation::Partial,
            None => Translation::None,
        }
    }

    /// The audio is in `target` already, by what the user fixed or what was heard.
    pub(super) fn same_language(&self, target: &str) -> bool {
        self.audio_language()
            .is_some_and(|spoken| lang::is_same_language(spoken, target))
    }

    /// The translation goes on by itself with what the recognition at work adds.
    fn following(&self) -> bool {
        let key = self.entry.text.key();
        self.run.is_some()
            && !matches!(self.translated.end, Some(End::Complete))
            && self.follow.as_ref().is_some_and(|f| {
                !self.same_language(&f.target) && key.is_none_or(|key| key == f.key)
            })
    }

    /// The button that opens the languages would do something: there is a text, no translation is
    /// at work or waited for, and neither a cast nor another file being opened holds it back.
    pub fn can_translate(&self) -> bool {
        self.translating.is_none()
            && !self.translated.wanted
            && !self.following()
            && !self.loading
            && !self.casting
            && self.media.is_some()
            && self.entry.text.srt.is_some()
    }

    /// A run into the current target can start.
    fn could_translate(&self) -> bool {
        let done = matches!(self.translated.end, Some(End::Complete));
        let target = self.target();
        self.translating.is_none()
            && !done
            && !self.loading
            && !self.casting
            && self.entry.text.srt.is_some()
            && lang::english_name(&target).is_some()
            && !self.same_language(&target)
    }

    /// A language of the menu. Another one than the current drops its lines; what is saved for it is
    /// shown first, and a run starts only for what is missing.
    pub(super) fn translate(&mut self, code: &str, a: &mut Actions) {
        let Some(target) = lang::transcript_target(code)
            .filter(|target| self.can_translate() && !self.same_language(target))
        else {
            return;
        };
        if self.models_deleting {
            a.push(Action::ModelsBusy);
            return;
        }
        if target != self.target() {
            self.drop_translation(a);
        }
        if self.settings.transcript_language.as_deref() != Some(target) {
            self.settings.transcript_language = Some(target.to_string());
            a.push(Action::KeepTranscriptLanguage(target.to_string()));
        }
        self.show_translations = true;
        self.follow = None;
        if !self.translated.looked || self.translated.looking_up.is_some() {
            self.translated.wanted = true;
        } else {
            self.start_asked(a);
        }
    }

    /// The run the user asked for, unless it is complete already. For audio that seems to be in the
    /// target by now it waits for the language to change. While a file is being opened it stays asked
    /// for; while the models are being deleted it is refused, as the button does.
    fn start_asked(&mut self, a: &mut Actions) {
        let target = self.target();
        if self.same_language(&target) {
            self.translated.wanted = false;
            self.follow = self.followed(target);
            return;
        }
        if self.loading && !matches!(self.translated.end, Some(End::Complete)) {
            self.translated.wanted = true;
            return;
        }
        self.translated.wanted = false;
        if let Some(key) = self.entry.text.key()
            && self.could_translate()
        {
            if self.models_deleting {
                a.push(Action::ModelsBusy);
            } else {
                self.start_translation(key, a);
            }
        }
    }

    /// What was asked for and could not start when its saved copy was answered.
    pub(super) fn start_wanted(&mut self, a: &mut Actions) {
        if self.translated.wanted && self.translated.looked && self.translated.looking_up.is_none()
        {
            self.start_asked(a);
        }
    }

    /// Nothing that was asked for starts any more.
    pub(super) fn forget_asked(&mut self) {
        self.follow = None;
        self.translated.wanted = false;
    }

    /// Starts the translation of the entry `key`; the caller has seen that it can.
    fn start_translation(&mut self, key: String, a: &mut Actions) {
        let target = self.target();
        let (Some(media), Some(target_name)) = (&self.media, lang::english_name(&target)) else {
            return;
        };
        let session = self.next_session;
        self.next_session += 1;
        a.push(Action::Translate(TranslationRequest {
            session,
            silent: false,
            setup_only: false,
            force_calibration: false,
            choice: self.settings.translation_choice,
            verdicts: Verdicts {
                saved: self.settings.translation_cpu_check.clone(),
                session: self.session_check.clone(),
            },
            media: PathBuf::from(&media.path),
            duration: media.duration,
            source: Source::Generated { key: key.clone() },
            source_tag: key,
            target: target.clone(),
            target_name: target_name.to_string(),
        }));
        self.translating = Some(Run {
            session,
            phase: TPhase::Preparing,
            percent: 0,
            target,
        });
        self.translated.end = None;
        self.translated.looked = true;
        self.translated.looking_up = None;
        self.forget_asked();
    }

    /// A saved translation that gives no line is forgotten, so that Translate is offered: the run
    /// serves the saved copy again or redoes it. It is not looked for again, and a run at work may
    /// still bring the lines.
    pub(super) fn forget_lost_translation(&mut self) {
        if self.translating.is_none() && self.translated.text.lost() {
            self.translated.text = Text::default();
            self.translated.end = None;
        }
    }

    pub(super) fn stop_translation(&mut self, a: &mut Actions) {
        if self.translating.take().is_some() {
            a.push(Action::StopTranslation);
        }
    }

    /// The text or the target is another one: what was translated does not go with it.
    pub(super) fn drop_translation(&mut self, a: &mut Actions) {
        self.stop_translation(a);
        self.follow = None;
        self.translated = Translated::default();
        self.join_lines();
    }

    /// Looks for a translation saved before, once there is a text.
    pub(super) fn look_up_translation(&mut self, a: &mut Actions) {
        if self.translated.looked || self.loading {
            return;
        }
        let target = self.target();
        let (Some(media), Some(key)) = (&self.media, self.entry.text.key()) else {
            return;
        };
        if self.same_language(&target) {
            return;
        }
        let (path, duration) = (media.path.clone(), media.duration);
        let request = self.request();
        a.push(Action::LookUpTranslation(TranslationLookup {
            request,
            path,
            duration,
            target,
            source_tag: key,
        }));
        self.translated.looked = true;
        self.translated.looking_up = Some(request);
    }

    /// The audio turned out to be in the target of the run, or of the language just chosen: it is
    /// dropped, and waits for the language to change, since the user asked for it.
    pub(super) fn drop_needless_translation(&mut self, a: &mut Actions) {
        let running = self.translating.as_ref().map(|run| run.target.clone());
        let asked = running.or_else(|| self.translated.wanted.then(|| self.target()));
        let Some(target) = asked.filter(|target| self.same_language(target)) else {
            return;
        };
        self.drop_translation(a);
        self.follow = self.followed(target);
    }

    /// What goes on by itself for the text of the entry.
    fn followed(&self, target: String) -> Option<Follow> {
        Some(Follow {
            path: self.media.as_ref()?.path.clone(),
            key: self.entry.text.key()?,
            target,
            automatic: false,
        })
    }

    /// The recognition added text: a translation that had caught up with it goes on. One that
    /// cannot start now waits for the next text.
    pub(super) fn text_grew(&mut self, a: &mut Actions) {
        if !self.could_translate() || self.models_deleting {
            return;
        }
        let key = self.entry.text.key();
        if let Some(follow) = self.follow.take_if(|f| Some(&f.key) == key.as_ref()) {
            self.start_translation(follow.key, a);
        }
    }

    pub(super) fn translate_event(&mut self, event: TranslateEvent, a: &mut Actions) {
        let current = self.translating.as_ref().map(|t| t.session);
        match event {
            TranslateEvent::Phase { session, .. }
            | TranslateEvent::Progress { session, .. }
            | TranslateEvent::Track { session, .. }
            | TranslateEvent::Calibrated { session, .. }
            | TranslateEvent::Finished { session, .. }
                if current != Some(session) => {}
            TranslateEvent::Phase { phase, .. } => {
                if let Some(run) = self.translating.as_mut() {
                    if matches!(phase, TPhase::Preparing | TPhase::Downloading) {
                        run.percent = 0;
                    }
                    run.phase = phase;
                }
            }
            TranslateEvent::Progress { percent, .. } => {
                if let Some(run) = self.translating.as_mut() {
                    run.percent = percent;
                }
            }
            TranslateEvent::Track { srt, .. } => {
                self.translated.text.asked = Some(self.read(srt.clone(), a));
                self.translated.text.srt = Some(srt);
            }
            // A verdict measured under a debug override counts for this session only.
            TranslateEvent::Calibrated { check, persist, .. } => match check {
                Some(check) if persist => a.push(Action::KeepCpuCheck(check)),
                Some(check) => self.session_check = Some(check),
                None => {}
            },
            TranslateEvent::Finished { outcome, .. } => self.translation_finished(outcome, a),
            TranslateEvent::Cached {
                request,
                target,
                srt,
                complete,
            } => {
                if self.translated.looking_up != Some(request) || target != self.target() {
                    return;
                }
                self.translated.looking_up = None;
                if let Some(srt) = srt {
                    self.translated.text.asked = Some(self.read(srt.clone(), a));
                    self.translated.text.srt = Some(srt);
                    self.translated.end = complete.then_some(End::Complete);
                }
                if self.translated.wanted {
                    self.start_asked(a);
                }
            }
            TranslateEvent::LookupAbandoned { request } => {
                let lost = self
                    .translated
                    .looking_up
                    .take_if(|asked| *asked == request);
                if lost.is_some() && self.translated.wanted {
                    self.start_asked(a);
                }
            }
            // Of the settings, of the subtitles and of the application.
            TranslateEvent::Calibrating { .. }
            | TranslateEvent::ModelsChanged
            | TranslateEvent::Covered { .. }
            | TranslateEvent::TrackAdded { .. }
            | TranslateEvent::Source { .. }
            | TranslateEvent::Hardware { .. }
            | TranslateEvent::Local { .. }
            | TranslateEvent::Answered { .. }
            | TranslateEvent::CredentialsCleaned => {}
        }
    }

    fn translation_finished(&mut self, outcome: TOutcome, a: &mut Actions) {
        let Some(run) = self.translating.take() else {
            return;
        };
        match outcome {
            TOutcome::Complete => {
                self.translated.end = Some(End::Complete);
                a.push(Action::Announce("transcript_translation_done"));
            }
            // Caught up with a text that is not growing: starts again when it does.
            TOutcome::UpTo => {
                self.translated.percent = run.percent;
                self.follow = self.followed(run.target);
            }
            TOutcome::Failed(fail) => self.translated.end = Some(End::Failed(fail)),
            TOutcome::Cancelled | TOutcome::Declined | TOutcome::NotReady | TOutcome::TooSlow => {}
        }
    }
}
