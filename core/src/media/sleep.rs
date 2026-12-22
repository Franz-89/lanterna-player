//! The sleep timer: what it waits for, what it does at the end, and the volume fade before.
//! Pure state; the app owns the clock and carries out the action.

use serde::{Deserialize, Serialize};

/// Minutes offered by the timer menu.
pub const SLEEP_MINUTES: [u32; 4] = [15, 30, 60, 90];

/// The volume falls to nothing over this long before the timer ends.
pub const FADE_MS: u64 = 10_000;

/// Seconds of the cancellable countdown before the PC is suspended or shut down.
pub const POWER_COUNTDOWN_SECS: u32 = 30;

/// What the timer does when it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SleepAction {
    /// Pause playback.
    #[default]
    Pause,
    /// Close the player.
    Close,
    /// Suspend the PC, after a countdown the user can cancel.
    Suspend,
    /// Shut the PC down, after a countdown the user can cancel.
    Shutdown,
}

impl SleepAction {
    pub const ALL: [SleepAction; 4] = [Self::Pause, Self::Close, Self::Suspend, Self::Shutdown];

    /// The actions that stop the PC and so get the countdown.
    pub fn needs_countdown(self) -> bool {
        matches!(self, Self::Suspend | Self::Shutdown)
    }
}

/// What the timer waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum SleepSetting {
    #[default]
    Off,
    Minutes(u32),
    /// The end of the file that plays.
    EndOfFile,
    /// The end of the last file of the playlist.
    EndOfPlaylist,
}

/// Volume factor (0..=1) for `remaining_ms` left before the end: 1 until the fade starts, then a
/// straight line down to 0.
/// The settings the sleep key goes through, in order: off, the minutes, the end of the file, the
/// end of the playlist, off again.
pub const LADDER: [SleepSetting; 7] = [
    SleepSetting::Off,
    SleepSetting::Minutes(SLEEP_MINUTES[0]),
    SleepSetting::Minutes(SLEEP_MINUTES[1]),
    SleepSetting::Minutes(SLEEP_MINUTES[2]),
    SleepSetting::Minutes(SLEEP_MINUTES[3]),
    SleepSetting::EndOfFile,
    SleepSetting::EndOfPlaylist,
];

impl SleepSetting {
    /// The setting the sleep key moves to from this one; one that is not on the ladder starts over
    /// from off.
    pub fn next(self) -> SleepSetting {
        let at = LADDER.iter().position(|s| *s == self).unwrap_or(0);
        LADDER[(at + 1) % LADDER.len()]
    }

    /// The number of minutes a label of this setting shows: what is left when known, else the
    /// minutes chosen. `None` for settings without minutes.
    pub fn label_minutes(self, minutes_left: Option<u32>) -> Option<u32> {
        match self {
            Self::Minutes(m) => Some(minutes_left.unwrap_or(m)),
            _ => None,
        }
    }
}

/// What the person did with the countdown dialog before a power action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerChoice {
    /// Pressed "Do it now".
    Now,
    /// Pressed Cancel.
    Cancel,
    /// Closed without a button (Esc, or the dialog could not be shown).
    Closed,
}

/// How the countdown dialog ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAnswer {
    /// "Do it now".
    Now,
    /// Cancel, Esc, or the dialog could not be shown: the computer stays on.
    Cancelled,
    /// The seconds ran out and the app closed the dialog.
    Expired,
}

/// Reads the dialog: `withdrawn` is whether the app closed it at the deadline. Only an explicit
/// "Do it now" or an unanswered deadline carries the action out.
pub fn read_power_answer(choice: PowerChoice, withdrawn: bool) -> PowerAnswer {
    match choice {
        PowerChoice::Now => PowerAnswer::Now,
        PowerChoice::Cancel => PowerAnswer::Cancelled,
        PowerChoice::Closed if withdrawn => PowerAnswer::Expired,
        PowerChoice::Closed => PowerAnswer::Cancelled,
    }
}

/// Whether an answer carries the action out, given whether the deadline passed.
pub fn power_goes_ahead(answer: PowerAnswer, deadline_passed: bool) -> bool {
    match answer {
        PowerAnswer::Now => true,
        PowerAnswer::Cancelled => false,
        PowerAnswer::Expired => deadline_passed,
    }
}

pub fn fade_gain(remaining_ms: u64) -> f64 {
    if remaining_ms >= FADE_MS {
        1.0
    } else {
        remaining_ms as f64 / FADE_MS as f64
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SleepTimer {
    setting: SleepSetting,
    /// Clock reading (ms) at which a minutes timer ends.
    deadline_ms: u64,
}

impl SleepTimer {
    pub fn setting(&self) -> SleepSetting {
        self.setting
    }

    pub fn is_active(&self) -> bool {
        self.setting != SleepSetting::Off
    }

    /// Starts (or replaces, or with `Off` clears) the timer at clock reading `now_ms`.
    pub fn set(&mut self, setting: SleepSetting, now_ms: u64) {
        self.setting = setting;
        if let SleepSetting::Minutes(m) = setting {
            self.deadline_ms = now_ms + u64::from(m) * 60_000;
        }
    }

    pub fn clear(&mut self) {
        self.setting = SleepSetting::Off;
    }

    /// Whole minutes left of a minutes timer, rounded up (a timer with 10 s left says 1).
    pub fn minutes_left(&self, now_ms: u64) -> Option<u32> {
        match self.setting {
            SleepSetting::Minutes(_) => {
                let left = self.deadline_ms.saturating_sub(now_ms);
                Some(left.div_ceil(60_000) as u32)
            }
            _ => None,
        }
    }

    /// The volume factor at `now_ms`: below 1 during the last [`FADE_MS`] of a minutes timer.
    pub fn minutes_gain(&self, now_ms: u64) -> f64 {
        match self.setting {
            SleepSetting::Minutes(_) => fade_gain(self.deadline_ms.saturating_sub(now_ms)),
            _ => 1.0,
        }
    }

    /// True once a minutes timer has run out; the timer is then cleared.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        if matches!(self.setting, SleepSetting::Minutes(_)) && now_ms >= self.deadline_ms {
            self.setting = SleepSetting::Off;
            return true;
        }
        false
    }

    /// The volume factor for the file's last seconds when the timer waits for the end of the file
    /// (or of the playlist, in its last file).
    pub fn end_gain(&self, remaining_secs: f64, is_last_file: bool) -> f64 {
        let waits = match self.setting {
            SleepSetting::EndOfFile => true,
            SleepSetting::EndOfPlaylist => is_last_file,
            _ => false,
        };
        if waits && remaining_secs.is_finite() && remaining_secs >= 0.0 {
            fade_gain((remaining_secs * 1000.0) as u64)
        } else {
            1.0
        }
    }

    /// A file reached its end. True when that is what the timer waited for; the timer is then
    /// cleared.
    pub fn file_ended(&mut self, is_last_file: bool) -> bool {
        let done = match self.setting {
            SleepSetting::EndOfFile => true,
            SleepSetting::EndOfPlaylist => is_last_file,
            _ => false,
        };
        if done {
            self.setting = SleepSetting::Off;
        }
        done
    }

    /// The playlist should go on to its next file at the end of this one although nothing else
    /// would move it: the timer waits for the end of the playlist.
    pub fn plays_through(&self) -> bool {
        self.setting == SleepSetting::EndOfPlaylist
    }
}

#[cfg(test)]
mod tests;
