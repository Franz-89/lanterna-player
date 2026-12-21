//! The sleep timer: setting it, fading the volume, and what happens when it ends.

use super::PowerCountdown;
use crate::app::App;
use crate::controls::osd::Osd;
use crate::dialogs::{self, Buttons};
use crate::platform::power::Power;
use crate::strings::{self, Key};
use crate::video::engine::CoreEvent;
use lanterna_core::media::sleep::{POWER_COUNTDOWN_SECS, SLEEP_MINUTES, SleepAction, SleepSetting};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::HWND;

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
        SleepSetting::Off => strings::text(Key::OsdSleepOff).into(),
        SleepSetting::Minutes(m) => strings::text_with(
            Key::OsdSleepMinutes,
            &[("minutes", &minutes_left.unwrap_or(m).to_string())],
        ),
        SleepSetting::EndOfFile => strings::text(Key::OsdSleepEndFile).into(),
        SleepSetting::EndOfPlaylist => strings::text(Key::OsdSleepEndPlaylist).into(),
    }
}

/// How the countdown dialog ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PowerAnswer {
    /// "Do it now".
    Now,
    /// Cancel, Esc, or the dialog could not be shown: the PC stays on.
    Cancelled,
    /// The 30 s ran out and the app closed the dialog.
    Expired,
}

/// Reads the dialog: `chosen` is the pressed button (0 Cancel, 1 Do it now) or `None` for Esc or a
/// closed dialog; `withdrawn` is whether the app closed it at the deadline. Only an explicit
/// "Do it now" or an unanswered deadline carries the action out.
pub(crate) fn read_power_answer(chosen: Option<usize>, withdrawn: bool) -> PowerAnswer {
    match chosen {
        Some(1) => PowerAnswer::Now,
        Some(_) => PowerAnswer::Cancelled,
        None if withdrawn => PowerAnswer::Expired,
        None => PowerAnswer::Cancelled,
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

/// Whether a load of `loaded` is another file than the one open when the countdown began
/// (`counting`). The same path again (late events, the Insta360 preview and original switching
/// places) is not: nobody opened anything.
pub(crate) fn other_load(counting: Option<&str>, loaded: &str) -> bool {
    counting != Some(loaded)
}

/// Whether the volume may fade: not while casting, with passthrough audio or with nothing open.
pub(crate) fn fade_allowed(casting: bool, passthrough: bool, open: bool) -> bool {
    !casting && !passthrough && open
}

/// Carries out an action that stops the PC.
pub(crate) fn run_power(power: &dyn Power, action: SleepAction) -> io::Result<()> {
    match action {
        SleepAction::Suspend => power.suspend(),
        SleepAction::Shutdown => power.shutdown(),
        SleepAction::Pause | SleepAction::Close => Ok(()),
    }
}

impl App {
    pub(crate) fn sleep_menu_state(&self) -> crate::menus::menu::SleepMenu {
        crate::menus::menu::SleepMenu {
            setting: self.series.sleep.setting(),
            minutes_left: self.series.sleep.minutes_left(self.series_now_ms()),
            action: self.settings.sleep_action,
        }
    }

    pub(crate) fn set_sleep_timer(&mut self, setting: SleepSetting) {
        let now = self.series_now_ms();
        log::info!("sleep timer: set to {setting:?}");
        self.series.sleep.set(setting, now);
        self.series.sleep_stopped = false;
        if setting == SleepSetting::Off {
            self.end_countdown_cancelled("the timer was turned off");
            self.restore_volume();
        }
        self.series_ensure_timer();
        let text = setting_text(setting, None);
        self.osd(Osd::Message(text));
    }

    pub(crate) fn cycle_sleep_timer(&mut self) {
        let next = next_setting(self.series.sleep.setting());
        self.set_sleep_timer(next);
    }

    pub(crate) fn set_sleep_action(&mut self, action: SleepAction) {
        if self.settings.sleep_action != action {
            self.settings.sleep_action = action;
            self.commit_settings(false);
        }
    }

    /// Returns whether the timer ran out in this beat.
    pub(super) fn tick_sleep(&mut self, now: u64) -> bool {
        let fired = self.series.sleep.tick(now);
        if fired {
            self.sleep_fire();
        }
        self.tick_power_countdown(now);
        // The end of the file is known only with a real duration: without one nothing fades.
        let end_gain = match self.info.as_ref().map(|i| i.duration) {
            Some(duration) if duration.is_finite() && duration > 0.0 => {
                let remaining = (duration - self.st.position).max(0.0);
                self.series.sleep.end_gain(remaining, self.is_last_file())
            }
            _ => 1.0,
        };
        let gain = self.series.sleep.minutes_gain(now).min(end_gain);
        self.apply_fade(gain);
        fired
    }

    /// Sets the volume to `gain` times the user's own; 1 gives the user's volume back.
    fn apply_fade(&mut self, gain: f64) {
        if gain >= 1.0 {
            self.restore_volume();
            return;
        }
        if !fade_allowed(
            self.cast_active(),
            self.passthrough_active(),
            self.has_media,
        ) {
            // A fade that was running gives the volume back.
            self.restore_volume();
            return;
        }
        let base = *self.series.fade.base.get_or_insert(self.st.volume);
        let volume = base * gain;
        self.engine
            .run_keyed("volume", move |p| p.set_volume(volume));
    }

    pub(crate) fn restore_volume(&mut self) {
        if let Some(base) = self.series.fade.base.take() {
            self.engine.run_keyed("volume", move |p| p.set_volume(base));
        }
    }

    /// The timer ran out.
    pub(crate) fn sleep_fire(&mut self) {
        let action = self.settings.sleep_action;
        log::info!("sleep timer: ended, {action:?}");
        // Pausing is asynchronous: until the player says so, the countdown and the end of the file
        // are held. A file that is already paused has nothing to wait for.
        self.series.sleep_stopped = action != SleepAction::Close && !self.st.paused;
        match action {
            SleepAction::Pause => {
                if !self.st.paused {
                    self.engine.run("sleep pause", |p| p.set_paused(true));
                }
                self.restore_volume();
                self.osd(Osd::Text(Key::OsdSleepPaused));
            }
            SleepAction::Close => self.request_close(),
            SleepAction::Suspend | SleepAction::Shutdown => {
                if !self.st.paused {
                    self.engine.run("sleep pause", |p| p.set_paused(true));
                }
                self.restore_volume();
                self.begin_power_countdown(action);
            }
        }
    }

    fn begin_power_countdown(&mut self, action: SleepAction) {
        if self.series.countdown.is_some() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let owner = self.hwnd.0 as isize;
        self.series.countdown_seq += 1;
        let id = self.series.countdown_seq;
        let events = Arc::clone(&self.events);
        let flag = Arc::clone(&stop);
        let key = if action == SleepAction::Shutdown {
            Key::SleepCountdownShutdown
        } else {
            Key::SleepCountdownSuspend
        };
        let text = strings::text_with(key, &[("seconds", &POWER_COUNTDOWN_SECS.to_string())]);
        let spawned = std::thread::Builder::new()
            .name("lanterna-sleep-countdown".into())
            .spawn(move || {
                let chosen = dialogs::confirm::show_choice(
                    HWND(owner as *mut _),
                    &text,
                    Buttons::SleepCountdown,
                    Some(Arc::clone(&flag)),
                )
                .unwrap_or_else(|e| {
                    log::warn!("cannot show the sleep countdown dialog: {e}");
                    Some(0)
                });
                let answer = read_power_answer(chosen, flag.load(Ordering::SeqCst));
                events.push(CoreEvent::PowerAnswer(id, answer));
            });
        if let Err(e) = spawned {
            // Without a way to cancel, the PC is left alone.
            log::warn!("cannot start the sleep countdown dialog: {e}");
            return;
        }
        log::info!("sleep timer: countdown before {action:?} started");
        self.series.countdown = Some(PowerCountdown {
            id,
            path: self.info.as_ref().map(|i| i.path.clone()),
            action,
            deadline_ms: self.series_now_ms() + u64::from(POWER_COUNTDOWN_SECS) * 1000,
            stop,
            expired: false,
            shown_secs: POWER_COUNTDOWN_SECS,
        });
        self.series_ensure_timer();
    }

    fn tick_power_countdown(&mut self, now: u64) {
        let Some(countdown) = self.series.countdown.as_mut() else {
            return;
        };
        let left = countdown.deadline_ms.saturating_sub(now);
        if left == 0 {
            if !countdown.expired {
                countdown.expired = true;
                countdown.stop.store(true, Ordering::SeqCst);
            }
            return;
        }
        let secs = left.div_ceil(1000) as u32;
        if secs != countdown.shown_secs {
            countdown.shown_secs = secs;
            let key = if countdown.action == SleepAction::Shutdown {
                Key::SleepCountdownOsdShutdown
            } else {
                Key::SleepCountdownOsdSuspend
            };
            let text = strings::text_with(key, &[("seconds", &secs.to_string())]);
            self.osd_for(Osd::Message(text), std::time::Duration::from_millis(1500));
        }
    }

    /// Ends the countdown as cancelled and leaves the PC alone: the user is awake (another file
    /// was opened or failed, a cast started, the timer was turned off). The dialog is closed; its
    /// late answer finds no countdown with its id and is ignored.
    pub(crate) fn end_countdown_cancelled(&mut self, why: &str) {
        let Some(countdown) = self.series.countdown.take() else {
            return;
        };
        log::info!("sleep timer: countdown cancelled, {why}");
        countdown.stop.store(true, Ordering::SeqCst);
        self.osd(Osd::Text(Key::OsdSleepCancelled));
    }

    /// The countdown dialog closed.
    pub(crate) fn on_power_answer(&mut self, id: u64, answer: PowerAnswer) {
        if self.series.countdown.as_ref().is_none_or(|c| c.id != id) {
            return;
        }
        let Some(countdown) = self.series.countdown.take() else {
            return;
        };
        if !power_goes_ahead(answer, countdown.expired) {
            self.osd(Osd::Text(Key::OsdSleepCancelled));
            return;
        }
        log::info!("sleep timer: {:?}", countdown.action);
        self.save_settings();
        if let Err(e) = run_power(self.series.power.as_ref(), countdown.action) {
            log::warn!("cannot {:?}: {e}", countdown.action);
            self.osd(Osd::error(Key::ErrorPower));
        }
    }
}
