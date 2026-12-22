//! The stops on their way to a TV, so that closing the app and the next cast can wait for them.

use crate::common::util::lock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long closing the app waits for the TV to be stopped (it has 3 s to answer).
pub const STOP_WAIT: Duration = Duration::from_millis(3200);

const POLL: Duration = Duration::from_millis(10);

/// The TVs (by [`CastDevice::key`](crate::cast::discovery::CastDevice::key)) with a stop under way, once for
/// each stop. Clones share the list.
#[derive(Debug, Clone, Default)]
pub struct Stops(Arc<Mutex<Vec<String>>>);

/// One stop under way, until dropped: from the request to when nothing sent before it can make the TV play.
pub(super) struct StopTicket {
    stops: Stops,
    tv: String,
}

impl Stops {
    pub(super) fn ticket(&self, tv: &str) -> StopTicket {
        lock(&self.0).push(tv.to_owned());
        StopTicket {
            stops: self.clone(),
            tv: tv.to_owned(),
        }
    }

    /// Waits at most `limit` for the stops under way. Call it after [`Cast::quit`](super::Cast::quit) when the
    /// app closes. True when none is left.
    pub fn wait(&self, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        while !lock(&self.0).is_empty() {
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(POLL);
        }
        true
    }

    /// Waits until no stop is under way to `tv`, or `cancel` is set: a cast that began earlier would be hit by
    /// it. It ends by itself, since every request to a TV has its time limit.
    pub(super) fn wait_for_tv(&self, tv: &str, cancel: &AtomicBool) {
        while !cancel.load(Ordering::SeqCst) && lock(&self.0).iter().any(|t| t == tv) {
            std::thread::sleep(POLL);
        }
    }
}

impl Drop for StopTicket {
    fn drop(&mut self) {
        let mut stops = lock(&self.stops.0);
        if let Some(i) = stops.iter().position(|t| *t == self.tv) {
            stops.swap_remove(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_waits_for_every_stop_and_a_cast_for_those_of_its_tv() {
        let stops = Stops::default();
        let go_on = AtomicBool::new(false);
        assert!(stops.wait(Duration::ZERO));
        let first = stops.ticket("a");
        let second = stops.ticket("a");
        drop(first);
        assert!(!stops.wait(Duration::from_millis(30)), "one is left");
        stops.wait_for_tv("b", &go_on);
        stops.wait_for_tv("a", &AtomicBool::new(true));
        let began = Instant::now();
        let worker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(second);
        });
        stops.wait_for_tv("a", &go_on);
        assert!(began.elapsed() >= Duration::from_millis(100));
        assert!(stops.wait(Duration::ZERO));
        worker.join().unwrap();
    }
}
