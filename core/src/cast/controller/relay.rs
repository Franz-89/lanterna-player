//! Position memory and the relay of the TV's events to the controller's listener.

use super::*;

#[derive(Default)]
pub(super) struct PosState {
    /// Positions are remembered only between a cast and a stop.
    active: bool,
    last: Option<f64>,
}

/// Forwards the session events to the listener and remembers the last position.
pub(super) struct Relay {
    pub(super) listener: Arc<dyn CastListener>,
    pub(super) pos: Mutex<PosState>,
}

impl Relay {
    pub(super) fn begin(&self, start_at: f64) {
        let mut p = lock(&self.pos);
        p.active = true;
        p.last = (start_at > MIN_START_AT).then_some(start_at);
    }

    pub(super) fn set(&self, t: f64) {
        let mut p = lock(&self.pos);
        if p.active {
            p.last = Some(t);
        }
    }

    /// Stops remembering and returns the last position.
    pub(super) fn finish(&self) -> Option<f64> {
        let mut p = lock(&self.pos);
        p.active = false;
        p.last.take()
    }
}

impl SessionListener for Relay {
    fn state(&self, state: TransportState) {
        self.listener.state(state);
    }
    fn position(&self, track_time: Option<f64>, duration: Option<f64>) {
        if let Some(t) = track_time {
            self.set(t);
        }
        self.listener.position(track_time, duration);
    }
    fn error(&self, command: CommandKind, error: DlnaError) {
        self.listener.error(command, error);
    }
    fn loaded(&self) {
        self.listener.loaded();
    }
}
