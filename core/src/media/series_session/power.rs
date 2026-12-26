//! The sleep timer at work: setting it, the fade before its end, the pause, and the countdown before the
//! computer goes down.

use super::{Effect, Facts, Notice, SeriesSession};
use crate::media::sleep::{
    POWER_COUNTDOWN_SECS, PowerAnswer, SleepAction, SleepSetting, power_goes_ahead,
};
use crate::media::volume_fade::{fade_allowed, gain_to_ask};

/// A suspend or shutdown on its way: its question is on screen, or a shutdown waits for a batch of
/// conversions before asking.
pub(super) struct PowerCountdown<L> {
    action: SleepAction,
    /// The load that was open when the timer fired: only another load counts as the user being awake.
    pub(super) load: Option<L>,
    /// `None` while the shutdown waits.
    question: Option<PowerQuestion>,
}

/// The countdown before the computer goes down, with its question on screen.
struct PowerQuestion {
    /// Tells the answer of this question from a late one of an earlier question.
    id: u64,
    deadline_ms: u64,
    /// The deadline passed and the app was told to close the question.
    expired: bool,
    shown_secs: u32,
}

impl<L> PowerCountdown<L> {
    pub(super) fn is_waiting(&self) -> bool {
        self.question.is_none()
    }
}

/// Only a shutdown would cut a batch off: a suspended computer goes on with it when it wakes.
fn waits_for_batch(action: SleepAction, f: &Facts) -> bool {
    action == SleepAction::Shutdown && f.converting
}

/// What the sleep timer's pause is doing to the next-episode countdown, the skips and the end of the file.
/// The pause is asynchronous: from the moment the timer fires until the player says it is paused the file
/// still reads as playing, and nothing may start a file then. Once paused, the hold lasts until the user
/// resumes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum SleepHold {
    #[default]
    None,
    /// The pause was asked for at this clock reading and is not reported yet.
    Pausing(u64),
    /// The file is paused by the sleep timer.
    Paused,
}

/// How long a pause request may stay unreported before the hold is dropped (the user resumed in the
/// meantime).
const PAUSE_REPORT_MS: u64 = 2_000;

/// How long past the deadline a countdown waits for its question to answer after the app closed it.
const FORCED_CLOSE_GRACE_MS: u64 = 3_000;

impl SleepHold {
    pub(super) fn is_held(self) -> bool {
        self != Self::None
    }

    pub(super) fn is_pausing(self) -> bool {
        matches!(self, Self::Pausing(_))
    }

    /// The hold after the player reported `paused`.
    pub(super) fn advance(self, paused: bool, now_ms: u64) -> Self {
        match self {
            Self::Pausing(_) | Self::Paused if paused => Self::Paused,
            Self::Pausing(since) if now_ms.saturating_sub(since) < PAUSE_REPORT_MS => self,
            _ => Self::None,
        }
    }
}

impl<L: Copy + PartialEq> SeriesSession<L> {
    pub fn sleep_setting(&self) -> SleepSetting {
        self.sleep.setting()
    }

    /// Whole minutes left of a timer set in minutes.
    pub fn sleep_minutes_left(&self, now_ms: u64) -> Option<u32> {
        self.sleep.minutes_left(now_ms)
    }

    pub fn set_sleep(&mut self, setting: SleepSetting, f: &Facts) -> Vec<Effect<L>> {
        log::info!("sleep timer: set to {setting:?}");
        self.sleep.set(setting, f.now_ms);
        if setting == SleepSetting::Off {
            self.cancel_power("the timer was turned off");
            self.restore_volume();
        } else {
            // The new timer counts alone: a shutdown that waited is dropped without a word of its own.
            self.countdown.take_if(|c| c.is_waiting());
        }
        // The end-of-file setting stops the next-episode countdown, so the button may go now.
        self.refresh_prompts(f);
        self.notice(Notice::SleepSet(setting));
        self.take()
    }

    /// The sleep key: the next setting of the ladder.
    pub fn cycle_sleep(&mut self, f: &Facts) -> Vec<Effect<L>> {
        self.set_sleep(self.sleep.setting().next(), f)
    }

    /// Returns whether the timer ran out in this beat.
    pub(super) fn tick_sleep(&mut self, f: &Facts) -> bool {
        let fired = self.sleep.tick(f.now_ms);
        if fired {
            self.sleep_fire(f);
        }
        self.tick_power(f);
        // The end of the file is known only with a real duration: without one nothing fades.
        let end_gain = if self.duration.is_finite() && self.duration > 0.0 {
            let remaining = (self.duration - f.position).max(0.0);
            self.sleep.end_gain(remaining, f.is_last)
        } else {
            1.0
        };
        let gain = self.sleep.minutes_gain(f.now_ms).min(end_gain);
        let allowed = fade_allowed(f.casting, f.passthrough, f.has_media);
        self.fade(gain_to_ask(gain, allowed));
        fired
    }

    fn fade(&mut self, gain: f64) {
        if gain < 1.0 || self.fading {
            self.fading = gain < 1.0;
            self.out.push(Effect::FadeGain(gain));
        }
    }

    pub(super) fn restore_volume(&mut self) {
        self.fade(1.0);
    }

    /// The timer ran out.
    pub(super) fn sleep_fire(&mut self, f: &Facts) {
        let action = f.sleep_action;
        log::info!("sleep timer: ended, {action:?}");
        if action == SleepAction::Close {
            self.restore_volume();
            self.out.push(Effect::Close);
            return;
        }
        if f.paused {
            self.hold = SleepHold::Paused;
        } else {
            self.hold = SleepHold::Pausing(f.now_ms);
            self.out.push(Effect::Pause);
        }
        self.restore_volume();
        if action == SleepAction::Pause {
            self.notice(Notice::SleepPaused);
        } else {
            self.begin_power(action, f);
        }
    }

    fn begin_power(&mut self, action: SleepAction, f: &Facts) {
        if self.countdown.is_some() {
            return;
        }
        let can = match action {
            SleepAction::Suspend => f.can_suspend,
            SleepAction::Shutdown => f.can_shutdown,
            SleepAction::Pause | SleepAction::Close => false,
        };
        // An action the system refuses is never started: say so and leave the computer alone.
        if !can {
            log::warn!("sleep timer: the system cannot {action:?}");
            self.notice(Notice::PowerFailed);
            return;
        }
        self.countdown = Some(PowerCountdown {
            action,
            load: self.load,
            question: None,
        });
        if waits_for_batch(action, f) {
            self.wait_for_batch();
        } else {
            self.ask_power(f);
        }
    }

    fn wait_for_batch(&mut self) {
        log::info!("sleep timer: the shutdown waits for the conversion");
        self.notice(Notice::SleepWaitsForConversion);
    }

    /// Shows the question of the pending action, with its full time.
    fn ask_power(&mut self, f: &Facts) {
        let Some(c) = self.countdown.as_mut() else {
            return;
        };
        let action = c.action;
        log::info!("sleep timer: countdown before {action:?} started");
        self.countdown_seq += 1;
        let id = self.countdown_seq;
        c.question = Some(PowerQuestion {
            id,
            deadline_ms: f.now_ms + u64::from(POWER_COUNTDOWN_SECS) * 1000,
            expired: false,
            shown_secs: POWER_COUNTDOWN_SECS,
        });
        self.out.push(Effect::AskPower {
            id,
            action,
            seconds: POWER_COUNTDOWN_SECS,
        });
    }

    /// Playback that goes on while a shutdown waits means the user is awake. A pause of the timer that is
    /// not reported yet is not that.
    pub(super) fn cancel_waiting_if_resumed(&mut self, f: &Facts) {
        let playing = f.has_media && !f.loading && !f.paused && !f.eof_reached;
        if playing
            && !self.hold.advance(f.paused, f.now_ms).is_pausing()
            && self.countdown.as_ref().is_some_and(|c| c.is_waiting())
        {
            self.cancel_power("playback was resumed");
        }
    }

    /// Whether a suspend or a shutdown is on its way: its question is open, or a shutdown waits for a batch.
    /// The app keeps the computer awake meanwhile.
    pub fn power_pending(&self) -> bool {
        self.countdown.is_some()
    }

    /// Another action chosen while a shutdown waits, which can take hours, takes the shutdown back.
    pub(super) fn cancel_waiting_if_action_changed(&mut self, f: &Facts) {
        if self
            .countdown
            .as_ref()
            .is_some_and(|c| c.is_waiting() && c.action != f.sleep_action)
        {
            self.cancel_power("another sleep action was chosen");
        }
    }

    fn tick_power(&mut self, f: &Facts) {
        self.cancel_waiting_if_action_changed(f);
        self.cancel_waiting_if_resumed(f);
        let Some(c) = self.countdown.as_mut() else {
            return;
        };
        let action = c.action;
        let Some(q) = c.question.as_mut() else {
            if !waits_for_batch(action, f) {
                self.ask_power(f);
            }
            return;
        };
        // A deadline found long past means the computer slept through it: whoever woke it is there, and nothing
        // may go down in front of them.
        if f.now_ms > q.deadline_ms + FORCED_CLOSE_GRACE_MS {
            self.cancel_power("the deadline was missed");
            return;
        }
        // Before the deadline is looked at: a batch that started meanwhile keeps the computer on.
        if waits_for_batch(action, f) {
            if f.sleep_action != action {
                self.cancel_power("another sleep action was chosen");
                return;
            }
            let id = q.id;
            c.question = None;
            self.out.push(Effect::ClosePower { id });
            self.wait_for_batch();
            return;
        }
        let left = q.deadline_ms.saturating_sub(f.now_ms);
        if left == 0 {
            if !q.expired {
                // The answer arrives from the closed question, as an unanswered deadline.
                q.expired = true;
                let id = q.id;
                self.out.push(Effect::ClosePower { id });
            } else if f.now_ms >= q.deadline_ms + FORCED_CLOSE_GRACE_MS {
                // The question was never shown, or ignored the close: never read as "do it".
                self.cancel_power("the dialog gave no answer");
            }
            return;
        }
        let seconds = left.div_ceil(1000) as u32;
        if seconds != q.shown_secs {
            q.shown_secs = seconds;
            self.out.push(Effect::PowerSeconds { action, seconds });
            self.notice(Notice::SleepIn { action, seconds });
        }
    }

    /// Ends the countdown, or the waiting, and leaves the computer alone: the user is awake, or the question
    /// gave no answer. A late answer finds no countdown with its number.
    pub(super) fn cancel_power(&mut self, why: &str) {
        if let Some(c) = self.countdown.take() {
            log::info!("sleep timer: countdown cancelled, {why}");
            if let Some(q) = c.question {
                self.out.push(Effect::ClosePower { id: q.id });
            }
            self.notice(Notice::SleepCancelled);
        }
    }

    /// The question `id` closed. The app reads `answer` at that moment (`sleep::read_power_answer`), so an
    /// Escape just before the deadline still cancels, and passes what it knows then: an answer never shuts
    /// down over a batch, nor long after its deadline.
    pub fn power_answered(&mut self, id: u64, answer: PowerAnswer, f: &Facts) -> Vec<Effect<L>> {
        let Some(c) = self.countdown.as_mut() else {
            return self.take();
        };
        let action = c.action;
        let Some(q) = c.question.take_if(|q| q.id == id) else {
            return self.take();
        };
        // The computer slept between the close of the question and its answer.
        let missed =
            answer == PowerAnswer::Expired && f.now_ms > q.deadline_ms + FORCED_CLOSE_GRACE_MS;
        let goes_ahead = power_goes_ahead(answer, q.expired) && !missed;
        if goes_ahead && waits_for_batch(action, f) && f.sleep_action == action {
            self.wait_for_batch();
            return self.take();
        }
        self.countdown = None;
        if goes_ahead && !waits_for_batch(action, f) {
            log::info!("sleep timer: {action:?}");
            self.out.push(Effect::RunPower(action));
        } else {
            self.notice(Notice::SleepCancelled);
        }
        self.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hold_lasts_from_the_firing_until_the_user_resumes() {
        let hold = SleepHold::Pausing(1_000);
        assert_eq!(hold.advance(false, 1_250), hold);
        let paused = hold.advance(true, 1_500);
        assert_eq!(paused, SleepHold::Paused);
        assert_eq!(paused.advance(true, 900_000), SleepHold::Paused);
        assert_eq!(paused.advance(false, 900_250), SleepHold::None);
    }

    #[test]
    fn a_pause_nobody_reports_is_given_up() {
        let hold = SleepHold::Pausing(1_000);
        assert!(hold.advance(false, 2_999).is_held());
        assert_eq!(hold.advance(false, 3_000), SleepHold::None);
        assert_eq!(SleepHold::None.advance(true, 0), SleepHold::None);
    }
}
