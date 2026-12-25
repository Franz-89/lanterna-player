//! The sequence a 360 look goes through: a drag, the coast after its release and the eased reset to
//! the initial view. Pure state: the host passes the clock (seconds on any steady clock, the same
//! one for every call) and applies the [`Change`] it gets back to the view, so nothing here waits on
//! mpv or a lock.

use super::{Inertia, LookDrag, RESET_DURATION, lerp_view};
use crate::common::motion::ease_out_cubic;
use crate::video360::view360::ViewState;

/// What the view must do next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    /// Turn by these angles (degrees).
    Rotate { dyaw: f64, dpitch: f64 },
    /// Take this view (a frame of the return, and its end, which is exactly the target).
    Set(ViewState),
}

#[derive(Debug, Clone, Copy)]
struct Coast {
    speed: Inertia,
    /// The clock of the last step (the release before the first one).
    last: f64,
}

#[derive(Debug, Clone, Copy)]
struct Reset {
    from: ViewState,
    to: ViewState,
    start: f64,
}

/// A drag, then the coast or the return that follows. At most one of the three runs at a time.
#[derive(Debug, Default)]
pub struct LookMotion {
    drag: Option<LookDrag>,
    coast: Option<Coast>,
    reset: Option<Reset>,
}

impl LookMotion {
    /// A drag starts at `from`; a coast or a return under way stops.
    pub fn begin_drag(&mut self, from: (f64, f64)) {
        self.stop();
        self.drag = Some(LookDrag::begin(from));
    }

    /// The pointer moved to `to` at `now` over a picture of `size` pixels seen with horizontal field of
    /// view `fov`. `None` when no drag runs or the pointer did not move.
    pub fn drag_to(
        &mut self,
        to: (f64, f64),
        now: f64,
        fov: f64,
        size: (f64, f64),
    ) -> Option<Change> {
        let (dyaw, dpitch) = self.drag.as_mut()?.moved(to, now, fov, size.0, size.1)?;
        Some(Change::Rotate { dyaw, dpitch })
    }

    /// The drag ends at `now`; with `coast` a fast release goes on turning. True when a drag ran.
    pub fn end_drag(&mut self, now: f64, coast: bool) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        if coast && let Some(speed) = drag.release(now) {
            self.coast = Some(Coast { speed, last: now });
        }
        true
    }

    /// Starts the eased return from `from` to `to` at `now`. False (nothing starts) when they are the
    /// same view.
    pub fn start_reset(&mut self, from: ViewState, to: ViewState, now: f64) -> bool {
        self.stop();
        if from == to {
            return false;
        }
        self.reset = Some(Reset {
            from,
            to,
            start: now,
        });
        true
    }

    /// Stops a coast or a return. A drag stays: it ends with the pointer.
    pub fn stop(&mut self) {
        self.coast = None;
        self.reset = None;
    }

    /// The next step of the return or the coast at `now`, `None` when neither runs.
    pub fn tick(&mut self, now: f64) -> Option<Change> {
        if let Some(r) = self.reset {
            let progress = (now - r.start) / RESET_DURATION;
            if progress >= 1.0 {
                self.reset = None;
                return Some(Change::Set(r.to));
            }
            let t = f64::from(ease_out_cubic(progress as f32));
            return Some(Change::Set(lerp_view(&r.from, &r.to, t)));
        }
        let coast = self.coast.as_mut()?;
        let (dyaw, dpitch) = coast.speed.step(now - coast.last);
        coast.last = now;
        if !coast.speed.is_moving() {
            self.coast = None;
        }
        Some(Change::Rotate { dyaw, dpitch })
    }

    /// A coast or a return runs: the host keeps ticking.
    pub fn is_moving(&self) -> bool {
        self.coast.is_some() || self.reset.is_some()
    }

    /// A drag runs.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }
}

#[cfg(test)]
mod tests;
