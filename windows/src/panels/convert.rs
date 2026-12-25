//! The panel that converts files. Its model and the session behind it are the core's; this keeps the
//! session while the panel is open or closed, draws, passes input on and does what the system must.

mod draw;
pub(crate) mod drop_target;
mod ui;

pub use draw::draw;

pub use lanterna_core::panels::convert::*;

use std::time::{Duration, Instant};

use lanterna_core::convert::Session;

use crate::platform::sleep_guard::SleepGuard;

/// The least time between two redraws asked for by the session's threads.
const FRAME: Duration = Duration::from_millis(16);

/// What the application keeps of the conversion. Everything is made when the panel is first opened.
#[derive(Default)]
pub(crate) struct ConvertState {
    session: Option<Session>,
    /// Held while a batch runs.
    awake: Option<SleepGuard>,
    /// When the session was last taken in.
    drawn: Option<Instant>,
    /// The question about closing during a batch is on screen.
    asking: bool,
    /// The user agreed to stop the batch and close.
    agreed: bool,
    /// The panel was opened on the start screen, whose button takes the focus back.
    pub(crate) from_start: bool,
}

/// How long a wake-up of the session waits, when the last one was less than a frame before.
fn frame_wait(drawn: Option<Instant>, now: Instant) -> Option<Duration> {
    let since = now.saturating_duration_since(drawn?);
    (since < FRAME).then(|| FRAME - since)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_is_taken_in_at_most_once_a_frame() {
        let t0 = Instant::now();
        assert_eq!(frame_wait(None, t0), None);
        assert_eq!(
            frame_wait(Some(t0), t0 + Duration::from_millis(6)),
            Some(Duration::from_millis(10))
        );
        assert_eq!(frame_wait(Some(t0), t0 + FRAME), None);
    }
}
