//! Polling until a condition holds.

use std::time::{Duration, Instant};

/// Polls `check` every `interval` until it returns true or `timeout` passes; returns whether it held.
/// The deadline is checked before each call, so a condition that turns true only after it counts as a
/// timeout.
pub fn poll_until(timeout: Duration, interval: Duration, mut check: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        if check() {
            return true;
        }
        std::thread::sleep(interval);
    }
    false
}
