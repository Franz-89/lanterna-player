//! The stops on their way to a TV, counted so that closing the app and the next start can wait for them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How long closing the app, or a new start, waits for the TV to be stopped (it has 3 s to answer).
pub const STOP_WAIT: Duration = Duration::from_millis(3200);

/// Clones share the count.
#[derive(Debug, Clone, Default)]
pub struct Stops(Arc<AtomicUsize>);

/// One stop in flight, until dropped.
pub(super) struct StopTicket(Stops);

impl Stops {
    pub(super) fn ticket(&self) -> StopTicket {
        self.0.fetch_add(1, Ordering::SeqCst);
        StopTicket(self.clone())
    }

    /// Waits at most `limit` for the stops under way. Call it after [`Cast::quit`](super::Cast::quit) when the
    /// app closes. True when none is left.
    pub fn wait(&self, limit: Duration) -> bool {
        self.wait_unless(limit, &AtomicBool::new(false))
    }

    /// [`Stops::wait`] that ends as soon as `cancel` is set.
    pub(super) fn wait_unless(&self, limit: Duration, cancel: &AtomicBool) -> bool {
        let end = Instant::now() + limit;
        loop {
            if self.0.load(Ordering::SeqCst) == 0 {
                return true;
            }
            if Instant::now() >= end || cancel.load(Ordering::SeqCst) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for StopTicket {
    fn drop(&mut self) {
        self.0.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_the_stops_under_way_within_the_limit() {
        let stops = Stops::default();
        assert!(stops.wait(Duration::ZERO));
        let ticket = stops.ticket();
        assert!(!stops.wait(Duration::from_millis(30)));
        assert!(!stops.wait_unless(Duration::from_secs(30), &AtomicBool::new(true)));
        let worker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            drop(ticket);
        });
        assert!(stops.wait(Duration::from_secs(10)));
        worker.join().unwrap();
    }
}
