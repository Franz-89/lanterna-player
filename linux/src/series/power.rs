//! The sleep timer's menu and settings, and the question before the computer suspends or shuts
//! down: its dialog, the system calls and what the system allows.

use std::cell::Cell;
use std::io;
use std::rc::Rc;

use adw::prelude::*;

use lanterna_core::media::series_session::{Notice, power_question};
use lanterna_core::media::sleep::{SleepAction, SleepSetting, read_power_answer};

use crate::app::state::{Inner, alive};
use crate::dialogs::confirm::{self, PowerChoice};
use crate::menus::SleepMenu;
use crate::platform::power::Power;

/// The question on screen. It is in the state before it can answer, so an answer finds it.
pub(crate) struct PowerDialog {
    /// The countdown of the session this question belongs to.
    id: u64,
    /// `None` until the dialog exists.
    dialog: Option<adw::AlertDialog>,
    /// The application closed the question because the time ran out.
    forced: Rc<Cell<bool>>,
}

/// Carries out an action that stops the PC, without blocking: `done` gets the result when the
/// system has answered (at once for the actions that do not leave the app).
pub(crate) fn run_power(
    power: &dyn Power,
    action: SleepAction,
    done: Box<dyn FnOnce(io::Result<()>)>,
) {
    match action {
        SleepAction::Suspend => power.suspend(done),
        SleepAction::Shutdown => power.shutdown(done),
        SleepAction::Pause | SleepAction::Close => done(Ok(())),
    }
}

impl Inner {
    /// Asks the system, once and without blocking, which power actions it allows; the open
    /// panel is refreshed when the answer arrives. Suspend and shut down count as unavailable
    /// until then.
    pub(crate) fn series_ask_power(self: &Rc<Self>) {
        let power = Rc::clone(&self.series.borrow().power);
        let weak = Rc::downgrade(self);
        power.query(Box::new(move || {
            alive(&weak, |i| {
                if i.panel_open() {
                    i.refresh_gear();
                }
            });
        }));
    }

    pub(crate) fn sleep_menu_state(self: &Rc<Self>) -> SleepMenu {
        self.series_ask_power();
        self.sleep_menu_now()
    }

    /// The sleep timer as it is now, without asking the system for its power abilities.
    pub(crate) fn sleep_menu_now(&self) -> SleepMenu {
        let now = self.series_now_ms();
        let sr = self.series.borrow();
        SleepMenu {
            setting: sr.session.sleep_setting(),
            minutes_left: sr.session.sleep_minutes_left(now),
            action: self.controller.settings().sleep_action,
            can_suspend: sr.power.can_suspend(),
            can_shutdown: sr.power.can_shutdown(),
        }
    }

    pub(crate) fn set_sleep_timer(self: &Rc<Self>, setting: SleepSetting) {
        self.series_ask_power();
        self.series_call(|s, f| s.set_sleep(setting, f));
        self.refresh_gear();
    }

    pub(crate) fn cycle_sleep_timer(self: &Rc<Self>) {
        let next = self.series.borrow().session.sleep_setting().next();
        self.set_sleep_timer(next);
    }

    pub(crate) fn set_sleep_action(self: &Rc<Self>, action: SleepAction) {
        let mut settings = self.controller.settings();
        if settings.sleep_action != action {
            settings.sleep_action = action;
            self.controller.update_settings(settings);
            self.refresh_gear();
        }
    }

    /// Shows the question for the countdown `id`. The dialog is in the state before anything can
    /// answer it (a dialog that cannot be shown answers at once).
    pub(super) fn show_power_question(self: &Rc<Self>, id: u64, action: SleepAction, seconds: u32) {
        let forced = Rc::new(Cell::new(false));
        self.series.borrow_mut().dialog = Some(PowerDialog {
            id,
            dialog: None,
            forced: Rc::clone(&forced),
        });
        let text = power_question(&crate::input::text_of, action, seconds);
        let weak = Rc::downgrade(self);
        let dialog = confirm::ask_power(&self.window, &text, move |choice| {
            alive(&weak, |i| i.power_question_closed(id, choice, forced.get()))
        });
        let mut sr = self.series.borrow_mut();
        if let Some(open) = sr.dialog.as_mut().filter(|d| d.id == id) {
            open.dialog = Some(dialog);
        }
    }

    /// The seconds left, for the text of the open question.
    pub(super) fn power_seconds(&self, action: SleepAction, seconds: u32) {
        let dialog = self
            .series
            .borrow()
            .dialog
            .as_ref()
            .and_then(|d| d.dialog.clone());
        if let Some(dialog) = dialog {
            dialog.set_body(&power_question(&crate::input::text_of, action, seconds));
        }
    }

    /// Closes the question `id` from the app. Without a button pressed by then it reads as withdrawn.
    pub(super) fn close_power_question(&self, id: u64) {
        let open = self
            .series
            .borrow()
            .dialog
            .as_ref()
            .filter(|d| d.id == id)
            .map(|d| (d.dialog.clone(), Rc::clone(&d.forced)));
        if let Some((dialog, forced)) = open {
            forced.set(true);
            if let Some(dialog) = dialog {
                dialog.force_close();
            }
        }
    }

    /// The question `id` closed: the answer is read now, so an Escape just before the deadline
    /// still cancels.
    fn power_question_closed(self: &Rc<Self>, id: u64, choice: PowerChoice, withdrawn: bool) {
        {
            let mut sr = self.series.borrow_mut();
            if sr.dialog.as_ref().is_some_and(|d| d.id == id) {
                sr.dialog = None;
            }
        }
        let answer = read_power_answer(choice, withdrawn);
        self.series_call(|s, f| s.power_answered(id, answer, f));
    }

    /// Saves what a computer that goes down would lose, then suspends or shuts down.
    pub(super) fn run_power_action(self: &Rc<Self>, action: SleepAction) {
        self.controller.save_recent_now();
        self.controller.checkpoint(None);
        let power = Rc::clone(&self.series.borrow().power);
        let weak = Rc::downgrade(self);
        run_power(
            power.as_ref(),
            action,
            Box::new(move |result| {
                if let Err(e) = result {
                    log::warn!("cannot {action:?}: {e}");
                    alive(&weak, |i| i.series_notice(Notice::PowerFailed));
                }
            }),
        );
    }
}
