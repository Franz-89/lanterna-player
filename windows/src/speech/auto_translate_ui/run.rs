//! Automatic translation: asking the user, answering, starting and finishing a run.

use crate::app::App;
use crate::dialogs::{self, Buttons};
use crate::speech::auto::{self};
use crate::speech::translate_ui::SubtitleSource;
use crate::speech::{SpeechEvent, TOutcome, TPhase, TranslateEvent, models};
use crate::strings::{self, Key};
use crate::video::engine::CoreEvent;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use windows::Win32::Foundation::HWND;

impl App {
    pub(crate) fn auto_ask(&mut self, source: &str, target: &str) {
        let Some(info) = &self.info else { return };
        let name = |code: &str| {
            let language = code.trim().split(['-', '_']).next().unwrap_or(code);
            strings::language_name(language).map_or_else(|| code.to_uppercase(), str::to_string)
        };
        let text = strings::text_with(
            Key::TranslateAskText,
            &[("source", &name(source)), ("target", &name(target))],
        );
        let never_label = strings::text(Key::TranslateAskNever);
        let (path, events, owner) = (
            info.path.clone(),
            Arc::clone(&self.events),
            self.hwnd.0 as isize,
        );
        self.auto.file.asked = true;
        let source = self.subtitle_source();
        let stop = self.auto.question_asked(source);
        std::thread::spawn(move || {
            let (yes, never) = dialogs::ask_with_check(
                HWND(owner as *mut _),
                &text,
                Buttons::Translate,
                never_label,
                Some(&stop),
            );
            let withdrawn = stop.load(Ordering::SeqCst);
            events.push(CoreEvent::Speech(SpeechEvent::Translate(
                TranslateEvent::AutoAnswer {
                    path,
                    yes,
                    never,
                    withdrawn,
                },
            )));
        });
    }

    /// The user starts translating the shown subtitles by hand: the question is moot, and not asked again for this file.
    pub(crate) fn auto_manual_start(&mut self) {
        self.auto.question_withdrawn(false);
    }

    /// The question is withdrawn when the shown subtitles are no longer the ones it was about.
    fn auto_withdraw_if_changed(&mut self) {
        if self
            .auto
            .question
            .as_ref()
            .is_some_and(|(_, asked)| *asked != self.subtitle_source())
        {
            self.auto.question_withdrawn(true);
        }
    }

    pub(crate) fn auto_answer(&mut self, path: String, yes: bool, never: bool, withdrawn: bool) {
        let source = self.subtitle_source();
        let current = self.auto.question_answered(source);
        if self.shutting_down {
            return;
        }
        match auto::answer(yes, never, current, withdrawn) {
            // Not an answer: nothing is declined, enabled or remembered; what is shown now may be asked about.
            auto::Answer::Withdrawn => self.auto_check(),
            auto::Answer::Enable => self.auto_enable_from_settings(),
            auto::Answer::Stale { never_ask } => {
                if never_ask {
                    self.settings.translate_never_ask = true;
                    self.commit_settings(false);
                }
                // What was asked is not what is open now: the question may come again for it.
                if !self.settings.translate_auto {
                    self.auto.file.asked = false;
                }
                self.auto_check();
            }
            auto::Answer::No {
                decline_file,
                never_ask,
            } => {
                if decline_file {
                    self.auto.file.declined = true;
                    self.auto.declined.insert(path);
                }
                if never_ask {
                    self.settings.translate_never_ask = true;
                    self.commit_settings(false);
                }
                self.auto_check();
            }
        }
    }

    pub(crate) fn auto_enable_from_settings(&mut self) {
        self.auto.question_withdrawn(false);
        self.settings.translate_auto = true;
        self.commit_settings(true);
        self.auto.opt_in_begins();
        self.auto.file.asked = true;
        self.auto_check();
    }

    pub(crate) fn auto_option_turned_off(&mut self) {
        self.auto.opt_in_ends();
    }

    /// An explicit failure (opt-in or a run that calibrated first): the option goes off and the settings
    /// say so. Debug overrides never persist a verdict, but they do not keep the option on.
    pub(crate) fn auto_disable(&mut self) {
        self.auto_option_turned_off();
        self.settings.translate_auto = false;
        self.commit_settings(true);
    }

    pub(crate) fn auto_follow(&mut self) -> auto::FollowAction {
        let action = auto::follow_action(
            self.settings.translate_auto,
            self.auto.file.took_over,
            self.auto_ready(),
        );
        if action == auto::FollowAction::Retry {
            self.auto_probe();
        }
        action
    }

    pub(crate) fn auto_start(&mut self, target: String, source: SubtitleSource) {
        let setup_only = source == SubtitleSource::Setup;
        let allowed = if setup_only {
            auto::may_setup(self.auto.enabling, self.cast_active())
        } else {
            self.auto_available()
        };
        if self.loading || !allowed {
            return;
        }
        // A run that calibrates first is not silent: a too slow processor is told to the user.
        let calibrates = self.translation_capacity().is_some_and(|cap| {
            auto::calibrates_first(
                models::choose(self.settings.translation_choice, &cap),
                cap.cpu,
            )
        });
        self.translate_begin(
            target,
            source,
            (!self.auto.enabling || self.auto_ready()) && !calibrates,
            false,
            false,
        );
        let Some(session) = self.translate_session() else {
            self.auto.enabling = false;
            return;
        };
        self.auto.run_begins(session, setup_only);
        self.auto.covered.clear();
        if !setup_only {
            self.auto.file.started = true;
            self.auto.resume = None;
        }
    }

    pub(crate) fn auto_phase(&mut self, session: u64, phase: TPhase) {
        if !self.auto_session(session)
            || !auto::begins_feedback(phase, self.auto.setup_only, self.auto.reached_translation)
        {
            return;
        }
        self.auto.reached_translation = true;
        if !self.loading
            && auto::feedback_active(self.auto.reached_translation, self.auto.file)
            && !self.translation_present()
        {
            self.auto.waiting = true;
            self.engine.run("hide subtitles while translating", |p| {
                p.set_subtitle_visibility(false)
            });
        }
    }

    pub(crate) fn auto_session(&self, session: u64) -> bool {
        self.auto.session == Some(session)
    }

    pub(crate) fn auto_track_added(&mut self, id: Option<i64>) {
        self.auto_withdraw_if_changed();
        if id.is_some() || self.auto.session.is_none() {
            self.auto_show_subtitles();
        }
    }

    pub(crate) fn auto_show_subtitles(&mut self) {
        if std::mem::take(&mut self.auto.waiting) {
            self.engine
                .run("show subtitles", |p| p.set_subtitle_visibility(true));
        }
    }

    pub(crate) fn auto_user_chose_subtitle(&mut self) {
        // Called before the choice is stored, so the shown subtitles cannot be compared yet.
        self.auto.question_withdrawn(true);
        self.auto_user_choice(false);
    }

    pub(crate) fn auto_user_choice(&mut self, stopped: bool) {
        if !auto::takes_over(
            self.auto.file,
            self.auto.waiting,
            self.auto.session.is_some(),
            stopped,
        ) {
            self.auto_recheck_source();
            return;
        }
        self.auto.file.took_over = true;
        self.auto.took_over.store(true, Ordering::SeqCst);
        self.auto.resume = None;
        self.auto_show_subtitles();
    }

    pub(crate) fn auto_finished(&mut self, session: u64, outcome: TOutcome, stopped: bool) -> bool {
        if !self.auto_session(session) {
            return false;
        }
        let owns_opt_in = self.auto.run_ends();
        self.auto.reached_translation = false;
        // A short translation can finish before the player acknowledges its first swap.
        if !matches!(outcome, TOutcome::Complete | TOutcome::UpTo) || !self.translation_present() {
            self.auto_show_subtitles();
        }
        // Only the opt-in this run was started under can be decided by its outcome: one that was turned
        // off and on again meanwhile is a new one.
        match auto::enable_result(owns_opt_in, outcome, stopped, self.shutting_down) {
            auto::EnableResult::Disable => self.auto_disable(),
            auto::EnableResult::Pending
                if outcome == TOutcome::NotReady && self.auto.not_ready_again() =>
            {
                self.auto.enabling = false
            }
            auto::EnableResult::Pending => {}
            // A run of the option already on that found the processor too slow turns the option off, as an opt-in does.
            auto::EnableResult::Done
                if auto::too_slow_turns_option_off(
                    outcome,
                    self.settings.translate_auto,
                    self.shutting_down,
                ) =>
            {
                self.auto_disable()
            }
            auto::EnableResult::Done if owns_opt_in => self.auto.enabling = false,
            auto::EnableResult::Done => {}
        }
        if (outcome == TOutcome::Complete && !self.auto_ready()) || outcome == TOutcome::NotReady {
            self.auto_downloaded();
        } else if outcome == TOutcome::TooSlow {
            self.auto_refresh_engine();
        }
        std::mem::take(&mut self.auto.setup_only)
    }

    pub(crate) fn auto_covered(&mut self, session: u64, ranges: Vec<(f64, f64)>) {
        if self.auto_session(session) {
            self.auto.covered = ranges;
        }
    }

    pub(crate) fn auto_working(&self) -> bool {
        auto::feedback_active(self.auto.reached_translation, self.auto.file)
            && !auto::position_covered(&self.auto.covered, self.st.position)
    }
}
