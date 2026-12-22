//! The sleep timer: setting it, fading the volume, and what happens when it ends.

use std::cell::Cell;
use std::io;
use std::rc::Rc;

use adw::prelude::*;
use std::time::Duration;

use lanterna_core::media::sleep::{POWER_COUNTDOWN_SECS, SLEEP_MINUTES, SleepAction, SleepSetting};

use super::{PowerCountdown, SleepHold};
use crate::app::state::{Inner, alive};
use crate::dialogs::confirm::{self, PowerChoice};
use crate::i18n::{self, Key};
use crate::menus::SleepMenu;
use crate::platform::power::Power;
use crate::theme;

/// The settings the sleep key goes through, in order.
pub(crate) const LADDER: [SleepSetting; 7] = [
    SleepSetting::Off,
    SleepSetting::Minutes(SLEEP_MINUTES[0]),
    SleepSetting::Minutes(SLEEP_MINUTES[1]),
    SleepSetting::Minutes(SLEEP_MINUTES[2]),
    SleepSetting::Minutes(SLEEP_MINUTES[3]),
    SleepSetting::EndOfFile,
    SleepSetting::EndOfPlaylist,
];

/// The next setting of the sleep key: off, the minutes, the end of the file, the end of the
/// playlist, off again.
pub(crate) fn next_setting(current: SleepSetting) -> SleepSetting {
    let at = LADDER.iter().position(|s| *s == current).unwrap_or(0);
    LADDER[(at + 1) % LADDER.len()]
}

/// What the user sees about the timer in words: the menu label and the message of a change.
pub(crate) fn setting_text(setting: SleepSetting, minutes_left: Option<u32>) -> String {
    match setting {
        SleepSetting::Off => i18n::text(Key::OsdSleepOff).into(),
        SleepSetting::Minutes(m) => i18n::text_with(
            Key::OsdSleepMinutes,
            &[("minutes", &minutes_left.unwrap_or(m).to_string())],
        ),
        SleepSetting::EndOfFile => i18n::text(Key::OsdSleepEndFile).into(),
        SleepSetting::EndOfPlaylist => i18n::text(Key::OsdSleepEndPlaylist).into(),
    }
}

/// The choice of a setting as the label of the menu and the gear panel.
pub(crate) fn setting_label(setting: SleepSetting) -> String {
    match setting {
        SleepSetting::Off => i18n::text(Key::SleepOff).to_string(),
        SleepSetting::Minutes(m) => {
            i18n::text_with(Key::SleepMinutes, &[("minutes", &m.to_string())])
        }
        SleepSetting::EndOfFile => i18n::text(Key::SleepEndFile).to_string(),
        SleepSetting::EndOfPlaylist => i18n::text(Key::SleepEndPlaylist).to_string(),
    }
}

/// The words of what happens when the timer ends.
pub(crate) fn action_label(action: SleepAction) -> &'static str {
    i18n::text(match action {
        SleepAction::Pause => Key::SleepThenPause,
        SleepAction::Close => Key::SleepThenClose,
        SleepAction::Suspend => Key::SleepThenSuspend,
        SleepAction::Shutdown => Key::SleepThenShutdown,
    })
}

/// How the countdown dialog ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PowerAnswer {
    /// "Do it now".
    Now,
    /// Cancel or Esc: the PC stays on.
    Cancelled,
    /// The 30 s ran out and the app closed the dialog.
    Expired,
}

/// Reads the dialog: `withdrawn` is whether the app closed it at the deadline. Only an explicit
/// "Do it now" or an unanswered deadline carries the action out.
pub(crate) fn read_power_answer(choice: PowerChoice, withdrawn: bool) -> PowerAnswer {
    match choice {
        PowerChoice::Now => PowerAnswer::Now,
        PowerChoice::Cancel => PowerAnswer::Cancelled,
        PowerChoice::Closed if withdrawn => PowerAnswer::Expired,
        PowerChoice::Closed => PowerAnswer::Cancelled,
    }
}

/// Whether an answer carries the action out, given whether the deadline passed.
pub(crate) fn power_goes_ahead(answer: PowerAnswer, deadline_passed: bool) -> bool {
    match answer {
        PowerAnswer::Now => true,
        PowerAnswer::Cancelled => false,
        PowerAnswer::Expired => deadline_passed,
    }
}

/// Carries out an action that stops the PC, without blocking: `done` gets the result when the system has answered (at once for the
/// actions that do not leave the app).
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

/// The fade asks for volumes a user cannot tell apart from their own change within this much.
const SAME_VOLUME: f64 = 0.6;
/// How many of the volumes the fade sent are remembered.
const SENT_KEPT: usize = 4;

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
        let now = self.series_now_ms();
        let sr = self.series.borrow();
        SleepMenu {
            setting: sr.sleep.setting(),
            minutes_left: sr.sleep.minutes_left(now),
            action: self.controller.settings().sleep_action,
            can_suspend: sr.power.can_suspend(),
            can_shutdown: sr.power.can_shutdown(),
        }
    }

    pub(crate) fn set_sleep_timer(self: &Rc<Self>, setting: SleepSetting) {
        let now = self.series_now_ms();
        log::info!("sleep timer: set to {setting:?}");
        self.series.borrow_mut().sleep.set(setting, now);
        self.series_ask_power();
        if setting == SleepSetting::Off {
            self.end_countdown_cancelled("the timer was turned off");
            self.restore_volume();
        }
        self.series_ensure_timer();
        // The end-of-file setting stops the next-episode countdown, so the prompt may go now.
        self.series_settings_changed();
        let text = setting_text(setting, None);
        self.osd(move || text.clone(), theme::OSD_HOLD);
        self.sleep_changed();
    }

    pub(crate) fn cycle_sleep_timer(self: &Rc<Self>) {
        let next = next_setting(self.series.borrow().sleep.setting());
        self.set_sleep_timer(next);
    }

    pub(crate) fn set_sleep_action(self: &Rc<Self>, action: SleepAction) {
        let mut settings = self.controller.settings();
        if settings.sleep_action != action {
            settings.sleep_action = action;
            self.controller.update_settings(settings);
            self.sleep_changed();
        }
    }

    /// The menu and the gear panel show the timer: they read it again.
    fn sleep_changed(self: &Rc<Self>) {
        self.refresh_gear();
    }

    /// Returns whether the timer ran out in this beat.
    pub(super) fn tick_sleep(self: &Rc<Self>, now: u64) -> bool {
        let fired = self.series.borrow_mut().sleep.tick(now);
        if fired {
            self.sleep_fire();
        }
        self.tick_power_countdown(now);
        // The end of the file is known only with a real duration: without one nothing fades.
        let duration = self.series.borrow().duration;
        let end_gain = if duration.is_finite() && duration > 0.0 {
            let remaining = (duration - self.controller.state().position).max(0.0);
            let last = self.is_last_file();
            self.series.borrow().sleep.end_gain(remaining, last)
        } else {
            1.0
        };
        let gain = self.series.borrow().sleep.minutes_gain(now).min(end_gain);
        self.apply_fade(gain);
        // The gear shows the minutes left: it follows when a minute goes by.
        let minutes = self.series.borrow().sleep.minutes_left(now);
        let changed =
            std::mem::replace(&mut self.series.borrow_mut().shown_minutes, minutes) != minutes;
        if changed && self.panel_open() {
            self.refresh_gear();
        }
        fired
    }

    /// Sets the volume to `gain` times the user's own; 1 gives the user's volume back.
    fn apply_fade(self: &Rc<Self>, gain: f64) {
        if gain >= 1.0 {
            self.restore_volume();
            return;
        }
        let fading = fade_allowed(
            self.cast_active(),
            self.controller.state().audio_passthrough,
            self.s.borrow().wanted,
        );
        if !fading {
            // A fade that was running gives the volume back.
            self.restore_volume();
            return;
        }
        let current = self.controller.state().volume;
        let volume = { fade_step(&mut self.series.borrow_mut().fade, current, gain) };
        // Not `Controller::set_volume`: the faded volume is never saved as the user's.
        self.controller
            .run("sleep fade", Some("volume"), move |p| p.set_volume(volume));
    }

    pub(crate) fn restore_volume(self: &Rc<Self>) {
        let base = {
            let mut sr = self.series.borrow_mut();
            sr.fade.sent.clear();
            sr.fade.base.take()
        };
        if let Some(base) = base {
            self.controller
                .run("sleep fade", Some("volume"), move |p| p.set_volume(base));
        }
    }

    /// The timer ran out.
    pub(crate) fn sleep_fire(self: &Rc<Self>) {
        let action = self.controller.settings().sleep_action;
        log::info!("sleep timer: ended, {action:?}");
        match action {
            SleepAction::Pause => {
                self.pause_for_sleep();
                self.restore_volume();
                self.osd(
                    || i18n::text(Key::OsdSleepPaused).to_owned(),
                    theme::OSD_HOLD,
                );
            }
            SleepAction::Close => self.window.close(),
            SleepAction::Suspend | SleepAction::Shutdown => {
                self.pause_for_sleep();
                self.restore_volume();
                self.begin_power_countdown(action);
            }
        }
    }

    fn pause_for_sleep(&self) {
        let paused = self.controller.state().paused;
        if !paused {
            self.controller.set_paused(true);
        }
        let now = self.series_now_ms();
        self.series.borrow_mut().sleep_hold = if paused {
            SleepHold::Paused
        } else {
            SleepHold::Pausing(now)
        };
    }

    fn begin_power_countdown(self: &Rc<Self>, action: SleepAction) {
        if self.series.borrow().countdown.is_some() {
            return;
        }
        // An action the system refuses is never started: say so and leave the PC alone.
        let can = self.series.borrow().power.can(action);
        if !can {
            log::warn!("sleep timer: the system cannot {action:?}");
            self.osd_error(|| i18n::text(Key::ErrorPower).to_owned());
            return;
        }
        let key = countdown_key(action);
        let text = i18n::text_with(key, &[("seconds", &POWER_COUNTDOWN_SECS.to_string())]);
        let forced = Rc::new(Cell::new(false));
        let weak = Rc::downgrade(self);
        let answered = Rc::clone(&forced);
        let dialog = confirm::ask_power(&self.window, &text, move |choice| {
            alive(&weak, |i| i.on_power_answer(choice, answered.get()))
        });
        log::info!("sleep timer: countdown before {action:?} started");
        let loaded_at = self.series.borrow().loaded_at;
        let deadline_ms = self.series_now_ms() + u64::from(POWER_COUNTDOWN_SECS) * 1000;
        self.series.borrow_mut().countdown = Some(PowerCountdown {
            action,
            deadline_ms,
            dialog,
            forced,
            expired: false,
            loaded_at,
            shown_secs: POWER_COUNTDOWN_SECS,
        });
        self.series_ensure_timer();
    }

    fn tick_power_countdown(self: &Rc<Self>, now: u64) {
        let (action, left, secs_changed, dialog, forced) = {
            let mut sr = self.series.borrow_mut();
            let Some(c) = sr.countdown.as_mut() else {
                return;
            };
            let left = c.deadline_ms.saturating_sub(now);
            let secs = left.div_ceil(1000) as u32;
            let changed = secs != c.shown_secs && left > 0;
            if left == 0 && c.expired {
                if !countdown_is_stuck(now, c.deadline_ms) {
                    return;
                }
                // The dialog never answered (it was never shown, or it ignored the forced close):
                // the countdown ends as cancelled, never as "do it".
                drop(sr);
                self.end_countdown_cancelled("the dialog gave no answer");
                return;
            }
            if left == 0 {
                c.expired = true;
                c.forced.set(true);
            } else if changed {
                c.shown_secs = secs;
            }
            (
                c.action,
                left,
                changed.then_some(secs),
                c.dialog.clone(),
                Rc::clone(&c.forced),
            )
        };
        if left == 0 {
            // The answer arrives through the dialog's callback, as an unanswered deadline.
            forced.set(true);
            dialog.force_close();
            return;
        }
        if let Some(secs) = secs_changed {
            let key = countdown_key(action);
            dialog.set_body(&i18n::text_with(key, &[("seconds", &secs.to_string())]));
            let osd_key = if action == SleepAction::Shutdown {
                Key::SleepCountdownOsdShutdown
            } else {
                Key::SleepCountdownOsdSuspend
            };
            let text = i18n::text_with(osd_key, &[("seconds", &secs.to_string())]);
            self.osd(move || text.clone(), Duration::from_millis(1500));
        }
    }

    /// Ends the countdown as cancelled and leaves the PC alone: the user is awake (another file
    /// was opened or failed, a cast started, the timer was turned off) or its dialog gave no answer.
    pub(crate) fn end_countdown_cancelled(self: &Rc<Self>, why: &str) {
        let Some(countdown) = self.series.borrow_mut().countdown.take() else {
            return;
        };
        log::info!("sleep timer: countdown cancelled, {why}");
        countdown.dialog.force_close();
        self.osd(
            || i18n::text(Key::OsdSleepCancelled).to_owned(),
            theme::OSD_HOLD,
        );
    }

    /// The countdown dialog closed.
    pub(crate) fn on_power_answer(self: &Rc<Self>, choice: PowerChoice, withdrawn: bool) {
        let Some(countdown) = self.series.borrow_mut().countdown.take() else {
            return;
        };
        let answer = read_power_answer(choice, withdrawn);
        if !power_goes_ahead(answer, countdown.expired) {
            self.osd(
                || i18n::text(Key::OsdSleepCancelled).to_owned(),
                theme::OSD_HOLD,
            );
            return;
        }
        log::info!("sleep timer: {:?}", countdown.action);
        self.controller.checkpoint(None);
        let power = Rc::clone(&self.series.borrow().power);
        let action = countdown.action;
        let weak = Rc::downgrade(self);
        run_power(
            power.as_ref(),
            action,
            Box::new(move |result| {
                if let Err(e) = result {
                    log::warn!("cannot {action:?}: {e}");
                    alive(&weak, |i| {
                        i.osd_error(|| i18n::text(Key::ErrorPower).to_owned())
                    });
                }
            }),
        );
    }
}

/// One fade step: the volume to ask for, `gain` times the user's own. A current volume the fade did
/// not ask for is the user's own change, whichever control made it: it becomes the one to give back.
pub(crate) fn fade_step(fade: &mut super::Fade, current: f64, gain: f64) -> f64 {
    let changed = fade
        .sent
        .iter()
        .all(|sent| (sent - current).abs() > SAME_VOLUME);
    if fade.base.is_none() || (changed && !fade.sent.is_empty()) {
        fade.base = Some(current);
        fade.sent.clear();
    }
    let volume = fade.base.unwrap_or(current) * gain;
    fade.sent.push(volume);
    if fade.sent.len() > SENT_KEPT {
        fade.sent.remove(0);
    }
    volume
}

/// Whether the volume may fade: not while casting, with passthrough audio or with nothing open.
pub(crate) fn fade_allowed(casting: bool, passthrough: bool, open: bool) -> bool {
    !casting && !passthrough && open
}

/// How long past the deadline a countdown waits for its dialog to answer after the forced close.
const FORCED_CLOSE_GRACE_MS: u64 = 1000;

/// Whether a countdown that was force-closed is still waiting for an answer that will not come.
pub(crate) fn countdown_is_stuck(now: u64, deadline_ms: u64) -> bool {
    now >= deadline_ms + FORCED_CLOSE_GRACE_MS
}

fn countdown_key(action: SleepAction) -> Key {
    if action == SleepAction::Shutdown {
        Key::SleepCountdownShutdown
    } else {
        Key::SleepCountdownSuspend
    }
}
