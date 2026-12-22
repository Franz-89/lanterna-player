//! The sleep timer: setting it, fading the volume, and what happens when it ends.

use super::PowerCountdown;
use crate::app::App;
use crate::controls::osd::Osd;
use crate::dialogs::{self, Buttons};
use crate::platform::power::Power;
use crate::strings::{self, Key};
use crate::video::engine::CoreEvent;
use lanterna_core::media::sleep::{
    POWER_COUNTDOWN_SECS, PowerAnswer, PowerChoice, SleepAction, SleepSetting, power_goes_ahead,
    read_power_answer,
};
use lanterna_core::media::volume_fade::{fade_allowed, gain_to_ask};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::HWND;

/// What the user sees about the timer in words: the menu label and the message of a change.
pub(crate) fn setting_text(setting: SleepSetting, minutes_left: Option<u32>) -> String {
    match setting {
        SleepSetting::Off => strings::text(Key::OsdSleepOff).into(),
        SleepSetting::Minutes(_) => strings::text_with(
            Key::OsdSleepMinutes,
            &[(
                "minutes",
                &setting.label_minutes(minutes_left).unwrap_or(0).to_string(),
            )],
        ),
        SleepSetting::EndOfFile => strings::text(Key::OsdSleepEndFile).into(),
        SleepSetting::EndOfPlaylist => strings::text(Key::OsdSleepEndPlaylist).into(),
    }
}

/// Which button of the countdown dialog was pressed (0 Cancel, 1 Do it now); `None` for Esc or a
/// dialog closed without one.
pub(crate) fn power_choice(chosen: Option<usize>) -> PowerChoice {
    match chosen {
        Some(1) => PowerChoice::Now,
        Some(_) => PowerChoice::Cancel,
        None => PowerChoice::Closed,
    }
}

/// Whether a load of `loaded` is another file than the one open when the countdown began
/// (`counting`). The same path again (late events, the Insta360 preview and original switching
/// places) is not: nobody opened anything.
pub(crate) fn other_load(counting: Option<&str>, loaded: &str) -> bool {
    counting != Some(loaded)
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
        let next = self.series.sleep.setting().next();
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

    /// Asks the player for `gain` times the user's volume; 1 gives the user's volume back. A fade
    /// that may not run any more (casting, passthrough, nothing open) ends too. The player keeps
    /// the user's volume: a change made during the fade is taken at once.
    fn apply_fade(&mut self, gain: f64) {
        let allowed = fade_allowed(
            self.cast_active(),
            self.passthrough_active(),
            self.has_media,
        );
        let gain = gain_to_ask(gain, allowed);
        if gain >= 1.0 && !self.series.fading {
            return;
        }
        self.series.fading = gain < 1.0;
        // Another key than the user's volume: a queued user change is never replaced by a beat.
        self.engine
            .run_keyed("sleep fade", move |p| p.set_fade_gain(gain));
    }

    pub(crate) fn restore_volume(&mut self) {
        if std::mem::take(&mut self.series.fading) {
            self.engine
                .run_keyed("sleep fade", |p| p.set_fade_gain(1.0));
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
                let answer = read_power_answer(power_choice(chosen), flag.load(Ordering::SeqCst));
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
