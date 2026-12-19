//! The option itself: turning it on and off, never asking again and the subtitle the user chose.

use super::*;

impl Inner {
    pub(crate) fn set_never_ask(&self) {
        let mut settings = self.controller.settings();
        settings.translate_never_ask = true;
        self.controller.update_settings(settings);
    }

    pub(crate) fn set_translate_auto(self: &Rc<Self>, on: bool) {
        let mut settings = self.controller.settings();
        settings.translate_auto = on;
        self.controller.update_settings(settings);
        self.refresh_settings_rows();
    }

    /// The user turned the option on (the settings switch or the answer Yes).
    pub(crate) fn auto_enable_from_settings(self: &Rc<Self>) {
        self.auto.borrow_mut().question_withdrawn(false);
        self.set_translate_auto(true);
        {
            let mut auto = self.auto.borrow_mut();
            auto.opt_in_begins();
            auto.file.asked = true;
        }
        self.auto_check();
    }

    pub(crate) fn auto_option_turned_off(&self) {
        self.auto.borrow_mut().opt_in_ends();
    }

    /// An explicit refusal (opt-in): the option goes off and the settings say so.
    pub(crate) fn auto_disable(self: &Rc<Self>) {
        self.auto_option_turned_off();
        self.set_translate_auto(false);
    }

    pub(crate) fn auto_follow(&self) -> FollowAction {
        let took_over = self.auto.borrow().file.took_over;
        let action = auto::follow_action(
            self.controller.settings().translate_auto,
            took_over,
            self.auto_ready(),
        );
        if action == FollowAction::Retry {
            self.auto_probe();
        }
        action
    }

    pub(crate) fn auto_start(self: &Rc<Self>, target: String, source: SubtitleSource) {
        let setup_only = source == SubtitleSource::Setup;
        let allowed = if setup_only {
            auto::may_setup(self.auto.borrow().enabling, self.cast_active())
        } else {
            self.auto_available()
        };
        if self.s.borrow().loading > 0 || !allowed {
            return;
        }
        // A run that checks the processor first is not silent: a too slow processor is told.
        let calibrates = self.auto.borrow().local.is_some_and(|l| l.calibrates);
        let silent = (!self.auto.borrow().enabling || self.auto_ready()) && !calibrates;
        self.translate_launch(
            target,
            source,
            Launch {
                announce: false,
                silent,
                force_calibration: false,
            },
        );
        let Some(session) = self.translate_session() else {
            self.auto.borrow_mut().enabling = false;
            return;
        };
        let mut auto = self.auto.borrow_mut();
        auto.run_begins(session, setup_only);
        auto.covered.clear();
        if !setup_only {
            auto.file.started = true;
            auto.resume = None;
        }
    }

    pub(crate) fn auto_phase(self: &Rc<Self>, session: u64, phase: TPhase) {
        if !self.auto_session(session) {
            return;
        }
        {
            let auto = self.auto.borrow();
            if !auto::begins_feedback(phase, auto.setup_only, auto.reached_translation) {
                return;
            }
        }
        let feedback = {
            let mut auto = self.auto.borrow_mut();
            auto.reached_translation = true;
            auto::feedback_active(auto.reached_translation, auto.file)
        };
        if self.s.borrow().loading == 0 && feedback && !self.translation_present() {
            self.auto.borrow_mut().waiting = true;
            self.set_subtitle_visible(false);
        }
        self.sync_working();
    }

    /// Shows or hides the subtitles of the player, without touching what is saved for the file.
    fn set_subtitle_visible(&self, visible: bool) {
        self.controller
            .on_player("subtitle visibility", move |player| {
                if let Err(e) = player.set_subtitle_visibility(visible) {
                    log::warn!("translate: cannot change the subtitle visibility: {e}");
                }
            });
    }

    pub(crate) fn auto_track_added(self: &Rc<Self>, id: Option<i64>) {
        self.auto_withdraw_if_changed();
        if id.is_some() || self.auto.borrow().session.is_none() {
            self.auto_show_subtitles();
        }
    }

    pub(crate) fn auto_show_subtitles(&self) {
        if std::mem::take(&mut self.auto.borrow_mut().waiting) {
            self.set_subtitle_visible(true);
        }
    }

    /// The viewer picks a subtitle (menu, key, list): called before the choice is stored.
    pub(crate) fn auto_user_chose_subtitle(self: &Rc<Self>) {
        self.auto.borrow_mut().question_withdrawn(true);
        self.auto_user_choice(false);
    }
}
