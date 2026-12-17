//! Pure maths of the 360 degree interaction: drag to angles, release velocity, inertia decay,
//! the animated return to the initial view and the numbers the compass shows. Nothing here touches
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
/// Not used by the drawn compass; it is the number an accessible value of the compass would read.
#[allow(dead_code)]
pub fn heading_degrees(yaw: f64) -> u32 {
    (yaw.rem_euclid(360.0).round() as u32) % 360
}

/// The field of view as shown in the OSD, in whole degrees.
pub fn fov_degrees(fov: f64) -> u32 {
    fov.clamp(FOV_MIN, FOV_MAX).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn dragging_a_quarter_of_the_width_turns_a_quarter_of_the_field_of_view() {
        let (dyaw, dpitch) = drag_to_angles(480.0, 0.0, 90.0, 1920.0, 1080.0);
        assert!(close(dyaw, -22.5), "{dyaw}");
        assert_eq!(dpitch, 0.0);
        let (dyaw, _) = drag_to_angles(-480.0, 0.0, 90.0, 1920.0, 1080.0);
        assert!(close(dyaw, 22.5), "scene follows the cursor");
    }

    #[test]
    fn vertical_drag_uses_the_vertical_field_of_view() {
        let fov_v = vertical_fov(90.0, 1920.0, 1080.0);
        assert!((fov_v - 58.7).abs() < 0.1, "{fov_v}");
        let (_, dpitch) = drag_to_angles(0.0, 270.0, 90.0, 1920.0, 1080.0);
        assert!(close(dpitch, fov_v / 4.0));
        let (_, up) = drag_to_angles(0.0, -270.0, 90.0, 1920.0, 1080.0);
        assert!(close(up, -fov_v / 4.0));
        // zooming in shrinks the angle per pixel
        let (zoomed, _) = drag_to_angles(100.0, 0.0, 45.0, 1920.0, 1080.0);
        let (wide, _) = drag_to_angles(100.0, 0.0, 90.0, 1920.0, 1080.0);
        assert!(zoomed.abs() < wide.abs());
        assert_eq!(drag_to_angles(5.0, 5.0, 90.0, 0.0, 0.0), (0.0, 0.0));
    }

    #[test]
    fn release_velocity_comes_from_the_last_moments() {
        // 2 degrees every 10 ms = 200 degrees per second to the right
        let samples: Vec<Sample> = (0..10)
            .map(|i| Sample {
                t: f64::from(i) * 0.01,
                dyaw: 2.0,
                dpitch: 0.0,
            })
            .collect();
        let v = Inertia::from_release(&samples, 0.095).expect("moving");
        assert!((v.vyaw - 200.0).abs() < 1.0, "{v:?}");
        assert!(v.vpitch.abs() < 1e-9);
        // a pause before the release leaves no inertia
        assert_eq!(Inertia::from_release(&samples, 0.5), None);
        // too little movement
        let slow = [
            Sample {
                t: 0.0,
                dyaw: 0.01,
                dpitch: 0.0,
            },
            Sample {
                t: 0.02,
                dyaw: 0.01,
                dpitch: 0.0,
            },
        ];
        assert_eq!(Inertia::from_release(&slow, 0.03), None);
        assert_eq!(Inertia::from_release(&[], 0.0), None);
        // one sample is not enough to tell a speed
        assert_eq!(Inertia::from_release(&samples[..1], 0.0), None);
    }

    #[test]
    fn release_velocity_is_capped() {
        let fast: Vec<Sample> = (0..6)
            .map(|i| Sample {
                t: f64::from(i) * 0.01,
                dyaw: 50.0,
                dpitch: 0.0,
            })
            .collect();
        let v = Inertia::from_release(&fast, 0.05).unwrap();
        assert!(close(v.speed(), INERTIA_MAX));
    }

    #[test]
    fn inertia_decays_exponentially_and_stops() {
        let mut v = Inertia {
            vyaw: 120.0,
            vpitch: 0.0,
        };
        let (d, _) = v.step(0.1);
        let k = (-0.1 / INERTIA_TAU).exp();
        assert!(close(v.vyaw, 120.0 * k), "{}", v.vyaw);
        assert!(close(d, 120.0 * INERTIA_TAU * (1.0 - k)));
        // total distance is v0 * tau however it is sliced into frames
        let (mut a, mut b) = (
            Inertia {
                vyaw: 120.0,
                vpitch: 60.0,
            },
            Inertia {
                vyaw: 120.0,
                vpitch: 60.0,
            },
        );
        let (mut ya, mut yb) = (0.0, 0.0);
        for _ in 0..200 {
            ya += a.step(0.016).0;
        }
        for _ in 0..100 {
            yb += b.step(0.032).0;
        }
        assert!((ya - yb).abs() < 0.01, "{ya} {yb}");
        assert!((ya - 120.0 * INERTIA_TAU).abs() < 0.1, "{ya}");
        let mut c = Inertia {
            vyaw: 300.0,
            vpitch: 0.0,
        };
        let mut steps = 0;
        while c.is_moving() {
            c.step(0.016);
            steps += 1;
            assert!(steps < 1000);
        }
        let secs = f64::from(steps) * 0.016;
        assert!(
            (secs - INERTIA_TAU * (300.0f64 / INERTIA_STOP).ln()).abs() < 0.05,
            "{secs}"
        );
    }

    #[test]
    fn a_long_frame_does_not_overshoot() {
        let mut v = Inertia {
            vyaw: 100.0,
            vpitch: 0.0,
        };
        let (d, _) = v.step(5.0);
        assert!(d < 100.0 * INERTIA_TAU * 0.3 + 1.0, "{d}");
    }

    #[test]
    fn view_interpolation_takes_the_short_way() {
        let from = ViewState {
            yaw: 170.0,
            pitch: 40.0,
            roll: 0.0,
            fov: 50.0,
        };
        let to = ViewState {
            yaw: -170.0,
            pitch: 0.0,
            roll: 0.0,
            fov: 90.0,
        };
        let mid = lerp_view(&from, &to, 0.5);
        assert!(close(mid.yaw.abs(), 180.0), "{}", mid.yaw);
        assert!(close(mid.pitch, 20.0) && close(mid.fov, 70.0));
        let end = lerp_view(&from, &to, 1.0);
        assert!(close(end.yaw, -170.0) && close(end.fov, 90.0));
        assert_eq!(lerp_view(&from, &to, 0.0).yaw, 170.0);
    }

    #[test]
    fn heading_and_field_of_view_labels() {
        assert_eq!(heading_degrees(0.0), 0);
        assert_eq!(heading_degrees(90.0), 90);
        assert_eq!(heading_degrees(-90.0), 270);
        assert_eq!(heading_degrees(180.0), 180);
        assert_eq!(heading_degrees(359.7), 0);
        assert_eq!(fov_degrees(74.6), 75);
        assert_eq!(fov_degrees(500.0), 120);
    }
}
