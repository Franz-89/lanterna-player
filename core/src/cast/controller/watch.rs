//! The wait for the TV's first request.

use super::*;

/// Waits until the server has served a request after `baseline` or `timeout` passes. Returns true
/// when the timeout passed with no request (and nobody cancelled): the TV is not connecting.
pub(crate) fn watch_for_request(
    requests: impl Fn() -> u64,
    baseline: u64,
    timeout: Duration,
    poll: Duration,
    cancelled: impl Fn() -> bool,
) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if cancelled() || requests() > baseline {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        thread::sleep(poll.min(deadline - now));
    }
}
