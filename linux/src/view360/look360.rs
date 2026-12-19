//! Pure maths of the 360 degree interaction: drag to angles, release velocity, inertia decay,
//! the animated return to the initial view and the numbers the orientation sphere shows. Nothing here touches
//! the toolkit, so all of it is unit tested. Same maths as the Windows app.

use lanterna_core::{FOV_MAX, FOV_MIN, ViewState};

/// Time constant of the inertia: the speed falls to 1/e of its value every 0.35 s.
pub const INERTIA_TAU: f64 = 0.35;
/// The inertia stops below this angular speed (degrees per second).
pub const INERTIA_STOP: f64 = 3.0;
/// Fastest release speed that is turned into inertia (degrees per second).
pub const INERTIA_MAX: f64 = 600.0;
/// Pointer samples older than this do not count towards the release speed.
const VELOCITY_WINDOW: f64 = 0.10;
/// A pointer that rested longer than this before the release leaves no inertia.
const VELOCITY_REST: f64 = 0.06;
/// Ctrl+arrows turn the view by this many degrees.
pub const KEY_STEP_DEG: f64 = 15.0;
/// Zoom factor of one wheel notch and of one Ctrl+Plus / Ctrl+Minus press.
pub const ZOOM_STEP: f64 = 1.1;

/// Vertical field of view implied by the horizontal one on a `w` x `h` picture (square pixels).
pub fn vertical_fov(fov_h: f64, w: f64, h: f64) -> f64 {
    if w <= 0.0 || h <= 0.0 {
        return fov_h;
    }
    2.0 * ((fov_h.to_radians() / 2.0).tan() * h / w)
        .atan()
        .to_degrees()
}

/// View change `(dyaw, dpitch)` for a pointer move of `(dx, dy)` pixels, so that the scene follows the
/// cursor: degrees per pixel are the horizontal field of view over the width, and the vertical one
/// over the height. Dragging right turns the view left; dragging down turns it up.
pub fn drag_to_angles(dx: f64, dy: f64, fov_h: f64, w: f64, h: f64) -> (f64, f64) {
    if w <= 0.0 || h <= 0.0 {
        return (0.0, 0.0);
    }
    let fov_v = vertical_fov(fov_h, w, h);
    (-dx * fov_h / w, dy * fov_v / h)
}

/// One pointer movement of a drag, as angles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// Seconds since a fixed origin.
    pub t: f64,
    pub dyaw: f64,
    pub dpitch: f64,
}

/// Angular velocity of the view (degrees per second).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inertia {
    pub vyaw: f64,
    pub vpitch: f64,
}

impl Inertia {
    /// Velocity at release from the recent samples (oldest first), or `None` when the pointer had
    /// stopped or moved too little to coast.
    pub fn from_release(samples: &[Sample], now: f64) -> Option<Inertia> {
        let newest = samples.last()?;
        if now - newest.t > VELOCITY_REST {
            return None;
        }
        let recent: Vec<&Sample> = samples
            .iter()
            .filter(|s| newest.t - s.t <= VELOCITY_WINDOW)
            .collect();
        let first = recent.first()?;
        let span = newest.t - first.t;
        if recent.len() < 2 || span < 0.008 {
            return None;
        }
        // The first sample only marks the start of the interval: its own movement happened before it.
        let (yaw, pitch) = recent[1..]
            .iter()
            .fold((0.0, 0.0), |(y, p), s| (y + s.dyaw, p + s.dpitch));
        let v = Inertia {
            vyaw: yaw / span,
            vpitch: pitch / span,
        };
        let speed = v.speed();
        let k = if speed > INERTIA_MAX {
            INERTIA_MAX / speed
        } else {
            1.0
        };
        let v = Inertia {
            vyaw: v.vyaw * k,
            vpitch: v.vpitch * k,
        };
        v.is_moving().then_some(v)
    }

    pub fn speed(&self) -> f64 {
        self.vyaw.hypot(self.vpitch)
    }

    /// True while the speed is above the stopping threshold.
    pub fn is_moving(&self) -> bool {
        self.speed() >= INERTIA_STOP
    }

    /// Advances by `dt` seconds and returns the angles `(dyaw, dpitch)` travelled. The speed decays
    /// exponentially; the distance is the exact integral over the step, so it does not depend on the
    /// frame rate.
    pub fn step(&mut self, dt: f64) -> (f64, f64) {
        let dt = dt.clamp(0.0, 0.1);
        let k = (-dt / INERTIA_TAU).exp();
        let travel = INERTIA_TAU * (1.0 - k);
        let out = (self.vyaw * travel, self.vpitch * travel);
        self.vyaw *= k;
        self.vpitch *= k;
        out
    }
}

/// The view `t` (0..1) of the way from `from` to `to`; yaw takes the short way round.
pub fn lerp_view(from: &ViewState, to: &ViewState, t: f64) -> ViewState {
    let dyaw = lanterna_core::view360::wrap_yaw(to.yaw - from.yaw);
    ViewState {
        yaw: lanterna_core::view360::wrap_yaw(from.yaw + dyaw * t),
        pitch: from.pitch + (to.pitch - from.pitch) * t,
        roll: to.roll,
        fov: from.fov + (to.fov - from.fov) * t,
    }
}

/// Heading shown to the user: the yaw as a compass bearing, 0..359 (0 straight ahead, 90 to the right).
/// Not used by the drawn orientation sphere; it is the number its accessible description reads.
pub fn heading_degrees(yaw: f64) -> u32 {
    (yaw.rem_euclid(360.0).round() as u32) % 360
}

/// The field of view as shown in the OSD, in whole degrees.
pub fn fov_degrees(fov: f64) -> u32 {
    fov.clamp(FOV_MIN, FOV_MAX).round() as u32
}

#[cfg(test)]
mod tests;
