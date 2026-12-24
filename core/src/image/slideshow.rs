//! Pure slideshow timer state machine (clock passed in, no threads or I/O).

use std::time::{Duration, Instant};

/// Tracks whether a slideshow is running and when the current picture is due to advance.
#[derive(Debug, Clone)]
pub struct Slideshow {
    interval: Duration,
    active: bool,
    /// Start of the current wait (`None` while loading or waiting for a video to end).
    since: Option<Instant>,
    /// Minimum wait for the current item (e.g. one pass of a short animation).
    min_duration: Duration,
    /// The held step may go now (what it waited for is done).
    go: bool,
}

impl Slideshow {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            active: false,
            since: None,
            min_duration: Duration::ZERO,
            go: false,
        }
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    pub fn set_interval(&mut self, interval: Duration) {
        self.interval = interval;
    }

    pub fn is_running(&self) -> bool {
        self.active
    }

    /// Starts the slideshow at `now`.
    pub fn start(&mut self, now: Instant) {
        self.active = true;
        self.since = Some(now);
        self.min_duration = Duration::ZERO;
        self.go = false;
    }

    /// Stops the slideshow.
    pub fn stop(&mut self) {
        self.active = false;
        self.since = None;
        self.min_duration = Duration::ZERO;
        self.go = false;
    }

    /// Holds the timer without stopping the slideshow (while loading the next file or while a
    /// video in the playlist plays to its end).
    pub fn hold(&mut self) {
        self.since = None;
        self.min_duration = Duration::ZERO;
        self.go = false;
    }

    /// Ends a hold made while the step waited for something: the step is due at once. Does
    /// nothing when the slideshow is stopped.
    pub fn release(&mut self) {
        self.go = self.active;
    }

    /// A new picture is on screen (or failed to open); waits at least `interval` and `min_duration`.
    pub fn shown(&mut self, now: Instant, min_duration: Duration) {
        if !self.active {
            return;
        }
        self.since = Some(now);
        self.min_duration = min_duration;
        self.go = false;
    }

    /// User interacted with the picture (zoom, pan, rotate): restarts the wait from `now`.
    pub fn interact(&mut self, now: Instant) {
        if self.active && self.since.is_some() {
            self.since = Some(now);
        }
    }

    /// Instant at which the current picture is due to advance, or `None` when stopped or held.
    pub fn deadline(&self) -> Option<Instant> {
        if !self.active {
            return None;
        }
        let since = self.since?;
        Some(since + self.interval.max(self.min_duration))
    }

    /// True when the current picture has been shown long enough and should advance.
    pub fn due(&self, now: Instant) -> bool {
        self.go || self.deadline().is_some_and(|at| now >= at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inactive_slideshow_is_never_due() {
        let t0 = Instant::now();
        let mut ss = Slideshow::new(Duration::from_secs(5));
        assert!(!ss.is_running());
        assert!(!ss.due(t0 + Duration::from_secs(100)));
        ss.shown(t0, Duration::ZERO);
        assert!(!ss.due(t0 + Duration::from_secs(100)));
    }

    #[test]
    fn advances_after_interval_and_respects_min_duration() {
        let t0 = Instant::now();
        let mut ss = Slideshow::new(Duration::from_secs(5));
        ss.start(t0);
        assert!(ss.is_running());
        assert!(!ss.due(t0 + Duration::from_secs(4)));
        assert!(ss.due(t0 + Duration::from_secs(5)));

        // Animation shorter than interval still waits the full interval.
        let t1 = t0 + Duration::from_secs(5);
        ss.shown(t1, Duration::from_secs(2));
        assert!(!ss.due(t1 + Duration::from_secs(4)));
        assert!(ss.due(t1 + Duration::from_secs(5)));

        // Animation longer than interval gets one full pass.
        let t2 = t1 + Duration::from_secs(5);
        ss.shown(t2, Duration::from_secs(8));
        assert!(!ss.due(t2 + Duration::from_secs(5)));
        assert!(!ss.due(t2 + Duration::from_secs(7)));
        assert!(ss.due(t2 + Duration::from_secs(8)));
    }

    #[test]
    fn interact_restarts_the_wait() {
        let t0 = Instant::now();
        let mut ss = Slideshow::new(Duration::from_secs(5));
        ss.start(t0);
        let t_int = t0 + Duration::from_secs(4);
        ss.interact(t_int);
        assert!(!ss.due(t0 + Duration::from_secs(5)));
        assert!(!ss.due(t_int + Duration::from_secs(4)));
        assert!(ss.due(t_int + Duration::from_secs(5)));
    }

    #[test]
    fn hold_suspends_timer_without_stopping_and_stop_clears_everything() {
        let t0 = Instant::now();
        let mut ss = Slideshow::new(Duration::from_secs(5));
        ss.start(t0);
        ss.hold();
        assert!(ss.is_running());
        assert_eq!(ss.deadline(), None);
        assert!(!ss.due(t0 + Duration::from_secs(100)));
        // Interacting while held (e.g. during a video) does not arm a timer.
        ss.interact(t0 + Duration::from_secs(10));
        assert!(!ss.due(t0 + Duration::from_secs(100)));

        ss.shown(t0 + Duration::from_secs(20), Duration::ZERO);
        assert!(ss.due(t0 + Duration::from_secs(25)));

        ss.stop();
        assert!(!ss.is_running());
        assert!(!ss.due(t0 + Duration::from_secs(100)));
    }

    #[test]
    fn a_released_hold_is_due_at_once_until_something_new_is_shown() {
        let t0 = Instant::now();
        let mut ss = Slideshow::new(Duration::from_secs(5));
        ss.release();
        assert!(!ss.due(t0), "a stopped slideshow stays quiet");

        ss.start(t0);
        ss.hold();
        assert!(!ss.due(t0 + Duration::from_secs(100)));
        ss.release();
        assert!(ss.due(t0));
        ss.hold();
        assert!(!ss.due(t0 + Duration::from_secs(100)));

        ss.release();
        ss.shown(t0, Duration::ZERO);
        assert!(!ss.due(t0));
        ss.release();
        ss.stop();
        assert!(!ss.due(t0 + Duration::from_secs(100)));
    }

    #[test]
    fn changing_interval_applies_to_running_slideshow() {
        let t0 = Instant::now();
        let mut ss = Slideshow::new(Duration::from_secs(10));
        ss.start(t0);
        assert!(!ss.due(t0 + Duration::from_secs(3)));

        ss.set_interval(Duration::from_secs(2));
        assert!(ss.due(t0 + Duration::from_secs(3)));

        ss.set_interval(Duration::from_secs(20));
        assert!(!ss.due(t0 + Duration::from_secs(15)));
        assert!(ss.due(t0 + Duration::from_secs(20)));
    }
}
