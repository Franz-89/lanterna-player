//! The "next episode" card for one file: when it appears, the countdown, and what ends it. Pure
//! state; the app owns the clock and starts the next file.

use super::chapters::{ChapterKind, SkipSegment};

/// Seconds before the end at which the card appears when the file has no credits chapter.
pub const LAST_SECS: f64 = 15.0;

/// The most one clock step may count: a longer gap (prompts were hidden, the app was busy) is not
/// time the countdown spent on screen.
const MAX_STEP_MS: u64 = 500;

/// Length of the countdown.
pub const COUNTDOWN_MS: u64 = 10_000;

/// Where the card appears: the start of the last credits chapter, else [`LAST_SECS`] before the
/// end. `None` when the duration is unknown or shorter than the lead time.
pub fn trigger_position(segments: &[SkipSegment], duration: f64) -> Option<f64> {
    // A credits chapter counts only in the second half: an "ending" near the start is a song.
    if let Some(credits) = segments
        .iter()
        .rev()
        .find(|s| s.kind == ChapterKind::Credits)
        .filter(|s| duration.is_finite() && duration > 0.0 && s.start >= duration / 2.0)
    {
        return Some(credits.start);
    }
    (duration.is_finite() && duration > 2.0 * LAST_SECS).then_some(duration - LAST_SECS)
}

/// What the card does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextView {
    /// Nothing is shown.
    Hidden,
    /// The card is shown with this much of the countdown left.
    Counting { remaining_ms: u64 },
    /// The countdown ended: start the next episode.
    PlayNow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Counting { remaining_ms: u64 },
    Cancelled,
    Done,
}

#[derive(Debug, Clone)]
pub struct NextEpisode {
    trigger: Option<f64>,
    /// The next file of the playlist is the following episode of the same series.
    candidate: bool,
    enabled: bool,
    phase: Phase,
    last_ms: Option<u64>,
}

impl NextEpisode {
    pub fn new(trigger: Option<f64>) -> Self {
        Self {
            trigger,
            candidate: false,
            enabled: true,
            phase: Phase::Idle,
            last_ms: None,
        }
    }

    pub fn set_candidate(&mut self, candidate: bool) {
        self.candidate = candidate;
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// The file has a trigger position for the card.
    pub fn has_trigger(&self) -> bool {
        self.trigger.is_some()
    }

    /// The next file is the following episode.
    pub fn is_candidate(&self) -> bool {
        self.candidate
    }

    pub fn is_cancelled(&self) -> bool {
        self.phase == Phase::Cancelled
    }

    fn armed(&self) -> bool {
        self.candidate && self.enabled
    }

    /// Looks at the playback `position` at clock reading `now_ms`. The countdown stands still
    /// while `paused`, and the card goes away when the position moves back before its trigger.
    pub fn update(&mut self, position: f64, paused: bool, now_ms: u64) -> NextView {
        let elapsed = now_ms
            .saturating_sub(self.last_ms.replace(now_ms).unwrap_or(now_ms))
            .min(MAX_STEP_MS);
        if !self.armed() {
            if matches!(self.phase, Phase::Counting { .. }) {
                self.phase = Phase::Idle;
            }
            return NextView::Hidden;
        }
        let Some(trigger) = self.trigger else {
            return NextView::Hidden;
        };
        match self.phase {
            Phase::Idle if position >= trigger => {
                self.phase = Phase::Counting {
                    remaining_ms: COUNTDOWN_MS,
                };
                NextView::Counting {
                    remaining_ms: COUNTDOWN_MS,
                }
            }
            Phase::Counting { remaining_ms } => {
                if position < trigger - 1.0 {
                    self.phase = Phase::Idle;
                    return NextView::Hidden;
                }
                let remaining_ms = if paused {
                    remaining_ms
                } else {
                    remaining_ms.saturating_sub(elapsed)
                };
                if remaining_ms == 0 {
                    self.phase = Phase::Done;
                    NextView::PlayNow
                } else {
                    self.phase = Phase::Counting { remaining_ms };
                    NextView::Counting { remaining_ms }
                }
            }
            Phase::Cancelled | Phase::Done | Phase::Idle => {
                if matches!(self.phase, Phase::Cancelled | Phase::Done) && position < trigger - 1.0
                {
                    // Seeking back before the trigger gives the card another chance.
                    self.phase = Phase::Idle;
                }
                NextView::Hidden
            }
        }
    }

    /// The card is not on screen (the prompts are hidden): the countdown does not count this time.
    pub fn hold(&mut self, now_ms: u64) {
        self.last_ms = Some(now_ms);
    }

    /// The user cancels: the file finishes and playback stops there.
    pub fn cancel(&mut self) {
        if matches!(self.phase, Phase::Counting { .. } | Phase::Idle) {
            self.phase = Phase::Cancelled;
        }
    }

    /// The user starts the next episode now.
    pub fn play_now(&mut self) -> bool {
        let counting = matches!(self.phase, Phase::Counting { .. });
        if counting {
            self.phase = Phase::Done;
        }
        counting
    }

    /// The file reached its end: true when the card was counting down and the next episode
    /// should start (the end came before the countdown did).
    pub fn file_ended(&mut self) -> bool {
        let counting = matches!(self.phase, Phase::Counting { .. }) && self.armed();
        if counting {
            self.phase = Phase::Done;
        }
        counting
    }
}

#[cfg(test)]
mod tests;
