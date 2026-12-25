//! The drag, the coast and the reset of the 360 look as `Player` methods. The sequence is
//! [`LookMotion`]; these take its lock, decide, drop it and only then change the view, so no lock is
//! held while `update_view` takes the view's. `now` is seconds on any steady clock, the same one for
//! every call.

use super::*;
use crate::video360::look::{Change, LookMotion};

impl Shared {
    /// Applies what the look decided to the view. True when there was something to apply.
    fn apply_look(&self, change: Option<Change>) -> bool {
        match change {
            Some(Change::Rotate { dyaw, dpitch }) => self.update_view(|v| ViewState {
                yaw: v.yaw + dyaw,
                pitch: v.pitch + dpitch,
                ..v
            }),
            Some(Change::Set(view)) => self.update_view(|_| view),
            None => return false,
        }
        true
    }

    fn with_look<R>(&self, f: impl FnOnce(&mut LookMotion) -> R) -> R {
        f(&mut lock(&self.look))
    }
}

impl Player {
    /// A drag of the view starts at `from` (the pointer, `y` growing downwards). Whatever moved the
    /// view by itself stops.
    pub fn look_begin(&self, from: (f64, f64)) {
        self.shared.with_look(|m| m.begin_drag(from));
    }

    /// The pointer moved to `to` over a picture of `size` pixels: the view follows. True when it moved.
    pub fn look_move(&self, to: (f64, f64), now: f64, size: (f64, f64)) -> bool {
        let Ok(s) = self.alive() else { return false };
        let fov = lock(&s.v360).view.fov;
        let change = s.with_look(|m| m.drag_to(to, now, fov, size));
        s.apply_look(change)
    }

    /// The drag ends; with `coast` a fast release goes on turning (see [`Player::look_tick`]). True
    /// when a drag was running.
    pub fn look_end(&self, now: f64, coast: bool) -> bool {
        self.shared.with_look(|m| m.end_drag(now, coast))
    }

    /// Starts the eased return to the initial view of the projection. False when the view is already
    /// there.
    pub fn look_reset(&self, now: f64) -> bool {
        let Ok(s) = self.alive() else { return false };
        let (from, to) = {
            let v = lock(&s.v360);
            (v.view, ViewState::initial(&v.projection))
        };
        s.with_look(|m| m.start_reset(from, to, now))
    }

    /// Stops a coast or a reset under way (a key, a zoom, a new file). A running drag stays.
    pub fn look_cancel(&self) {
        self.shared.with_look(|m| m.stop());
    }

    /// Advances the coast or the reset to `now` and returns whether more ticks are needed. The host
    /// ticks once per frame while this is true and shows the view again after each call.
    pub fn look_tick(&self, now: f64) -> bool {
        let Ok(s) = self.alive() else { return false };
        let change = s.with_look(|m| m.tick(now));
        s.apply_look(change);
        s.with_look(|m| m.is_moving())
    }

    /// A coast or a reset runs: the host keeps its timer.
    pub fn look_is_moving(&self) -> bool {
        self.shared.with_look(|m| m.is_moving())
    }

    /// A drag runs.
    pub fn look_is_dragging(&self) -> bool {
        self.shared.with_look(|m| m.is_dragging())
    }
}
