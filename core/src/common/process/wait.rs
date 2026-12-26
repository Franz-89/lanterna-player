//! Waiting for a child: how long, on a computer that may go to sleep meanwhile, and what becomes of
//! one that does not end.

use std::io;
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

/// A turn of a waiting loop, which takes some milliseconds, is longer than this only when the computer
/// slept, or was as good as asleep.
const ASLEEP: Duration = Duration::from_secs(5);

/// Tells a waiting loop that the computer slept. The clock of Windows runs on meanwhile; those of
/// Linux and macOS stand still, and there is nothing to tell.
pub(super) struct Turns {
    last: Instant,
}

impl Turns {
    pub fn new(now: Instant) -> Turns {
        Turns { last: now }
    }

    /// To be called at each turn: whether the computer slept since the one before.
    pub fn slept(&mut self, now: Instant) -> bool {
        let slept = now.saturating_duration_since(self.last) > ASLEEP;
        self.last = now;
        slept
    }
}

/// A time limit that starts again when the computer has slept.
pub(super) struct Countdown {
    turns: Turns,
    since: Instant,
    limit: Duration,
}

impl Countdown {
    pub fn new(limit: Duration, now: Instant) -> Countdown {
        Countdown {
            turns: Turns::new(now),
            since: now,
            limit,
        }
    }

    /// To be called at each turn of the loop: whether the time is over.
    pub fn over(&mut self, now: Instant) -> bool {
        if self.turns.slept(now) {
            self.since = now;
        }
        now.saturating_duration_since(self.since) >= self.limit
    }
}

/// How a child is ended.
#[derive(Clone, Copy)]
pub(super) struct Ending {
    pub kill: fn(&mut Child) -> io::Result<()>,
    /// How long a killed child is waited for. One that is inside a driver, or waits for a disk that
    /// does not answer, ends only when that lets it go.
    pub patience: Duration,
}

impl Ending {
    pub const KILL: Ending = Ending {
        kill: Child::kill,
        patience: Duration::from_secs(5),
    };
}

/// A child that is ended and reaped with its owner, so that no way out of a run leaves it behind.
pub(super) struct Reaped {
    /// `None` once it has ended, or was left to a thread of its own.
    child: Option<Child>,
    ending: Ending,
}

impl Reaped {
    pub fn new(child: Child, ending: Ending) -> Reaped {
        Reaped {
            child: Some(child),
            ending,
        }
    }

    pub fn child(&mut self) -> &mut Child {
        self.child.as_mut().expect("the child has not been ended")
    }

    /// Ends the child. False when it does not end: a thread of its own then waits for it, and its
    /// pipes stay open.
    pub fn end(mut self) -> bool {
        self.reap()
    }

    fn reap(&mut self) -> bool {
        let Some(mut child) = self.child.take() else {
            return true;
        };
        // Neither does anything to a child already waited for.
        let _ = (self.ending.kill)(&mut child);
        let mut countdown = Countdown::new(self.ending.patience, Instant::now());
        while let Ok(None) = child.try_wait() {
            if countdown.over(Instant::now()) {
                log::warn!("process {} does not end, it is left behind", child.id());
                thread::spawn(move || child.wait());
                return false;
            }
            thread::sleep(Duration::from_millis(1));
        }
        true
    }
}

impl Drop for Reaped {
    fn drop(&mut self) {
        self.reap();
    }
}

#[cfg(test)]
mod tests;
