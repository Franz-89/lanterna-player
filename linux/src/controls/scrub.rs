//! Rate limit of the keyframe seeks sent while the seek bar is dragged. The exact seek on release
//! always goes out, so a dropped intermediate seek costs nothing.

use std::time::{Duration, Instant};

pub struct Throttle {
    interval: Duration,
    last: Option<Instant>,
}

impl Throttle {
    pub const fn new(interval: Duration) -> Throttle {
        Throttle {
            interval,
            last: None,
        }
    }

    /// True (and the clock restarts) when `interval` has passed since the last accepted call.
    pub fn allow(&mut self, now: Instant) -> bool {
        if self
            .last
            .is_none_or(|t| now.saturating_duration_since(t) >= self.interval)
        {
            self.last = Some(now);
            true
        } else {
            false
        }
    }

    /// Time left before the next call is accepted.
    pub fn remaining(&self, now: Instant) -> Duration {
        self.last.map_or(Duration::ZERO, |t| {
            self.interval
                .saturating_sub(now.saturating_duration_since(t))
        })
    }

    /// Forgets the last call, so the next one is accepted.
    pub fn reset(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests;
