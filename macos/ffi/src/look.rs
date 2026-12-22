//! The 360 look rules of core (`video360::look`, `video360::orient`) for the Mac app: drag to angles,
//! inertia, the animated return, the numbers the compass shows and the geometry of the orientation sphere.
//! Calls are cheap and take plain numbers: the app calls one of them per pointer move or per frame.

use std::sync::Mutex;

use lanterna_core::video360::{look as core, orient};

use crate::view360::ViewState;

/// A change of the view in degrees.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct LookAngles {
    pub dyaw: f64,
    pub dpitch: f64,
}

/// Angular velocity of the view after the pointer was released, in degrees per second.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct LookInertia {
    pub vyaw: f64,
    pub vpitch: f64,
}

impl From<core::Inertia> for LookInertia {
    fn from(v: core::Inertia) -> Self {
        LookInertia {
            vyaw: v.vyaw,
            vpitch: v.vpitch,
        }
    }
}

/// One step of the inertia: the angles travelled and the speed left, `None` when it has stopped.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct LookInertiaStep {
    pub travelled: LookAngles,
    pub next: Option<LookInertia>,
}

/// The fixed numbers of the 360 look.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct LookConstants {
    /// Degrees one arrow key press turns the view.
    pub key_step_deg: f64,
    /// Zoom factor of one wheel notch.
    pub zoom_step: f64,
    /// Length of the animated return to the initial view, in seconds.
    pub reset_seconds: f64,
}

#[uniffi::export]
pub fn look_constants() -> LookConstants {
    LookConstants {
        key_step_deg: core::KEY_STEP_DEG,
        zoom_step: core::ZOOM_STEP,
        reset_seconds: core::RESET_DURATION,
    }
}

/// One pointer drag over the picture: remembers the last position and the recent movements that become
/// inertia on release. `y` grows downwards (the app flips AppKit's).
#[derive(uniffi::Object)]
pub struct LookDrag {
    inner: Mutex<core::LookDrag>,
}

#[uniffi::export]
impl LookDrag {
    #[uniffi::constructor]
    pub fn begin(x: f64, y: f64) -> Self {
        LookDrag {
            inner: Mutex::new(core::LookDrag::begin((x, y))),
        }
    }

    /// The pointer moved to `(x, y)` at `now` seconds over a `width` x `height` picture seen with the
    /// horizontal field of view `fov`. The view change to apply, `None` when the pointer did not move.
    pub fn moved(
        &self,
        x: f64,
        y: f64,
        now: f64,
        fov: f64,
        width: f64,
        height: f64,
    ) -> Option<LookAngles> {
        let mut drag = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        drag.moved((x, y), now, fov, width, height)
            .map(|(dyaw, dpitch)| LookAngles { dyaw, dpitch })
    }

    /// The coasting speed at release time `now`, `None` when the view stays where it is.
    pub fn release(&self, now: f64) -> Option<LookInertia> {
        let drag = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        drag.release(now).map(Into::into)
    }
}

/// Advances the inertia by `dt` seconds.
#[uniffi::export]
pub fn look_inertia_step(inertia: LookInertia, dt: f64) -> LookInertiaStep {
    let mut v = core::Inertia {
        vyaw: inertia.vyaw,
        vpitch: inertia.vpitch,
    };
    let (dyaw, dpitch) = v.step(dt);
    LookInertiaStep {
        travelled: LookAngles { dyaw, dpitch },
        next: v.is_moving().then(|| v.into()),
    }
}

/// The view `t` (0 to 1) of the way from `from` to `to`; yaw takes the short way round.
#[uniffi::export]
pub fn look_lerp_view(from: ViewState, to: ViewState, t: f64) -> ViewState {
    let lerp = |v: ViewState| lanterna_core::ViewState {
        yaw: v.yaw,
        pitch: v.pitch,
        roll: v.roll,
        fov: v.fov,
    };
    core::lerp_view(&lerp(from), &lerp(to), t).into()
}

/// The heading the compass shows for a yaw, 0 to 359.
#[uniffi::export]
pub fn look_heading_degrees(yaw: f64) -> u32 {
    core::heading_degrees(yaw)
}

/// The field of view the message shows, in whole degrees.
#[uniffi::export]
pub fn look_fov_degrees(fov: f64) -> u32 {
    core::fov_degrees(fov)
}

/// A world vector as the viewer sees it (see `orient::Seen`).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct SeenVector {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl From<orient::Seen> for SeenVector {
    fn from(s: orient::Seen) -> Self {
        SeenVector {
            x: s.x,
            y: s.y,
            z: s.z,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum OrientAxis {
    X,
    Y,
    Z,
}

/// One half of a world axis as the viewer sees it.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct OrientArm {
    pub axis: OrientAxis,
    pub positive: bool,
    pub end: SeenVector,
}

/// What the orientation sphere draws for a view: the horizon and the meridian as closed curves, and the six
/// axis halves, the farthest first.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct OrientScene {
    pub horizon: Vec<SeenVector>,
    pub meridian: Vec<SeenVector>,
    pub arms: Vec<OrientArm>,
}

#[uniffi::export]
pub fn orient_scene(yaw: f64, pitch: f64, roll: f64) -> OrientScene {
    OrientScene {
        horizon: orient::horizon(yaw, pitch, roll)
            .into_iter()
            .map(Into::into)
            .collect(),
        meridian: orient::meridian(yaw, pitch, roll)
            .into_iter()
            .map(Into::into)
            .collect(),
        arms: orient::arms(yaw, pitch, roll)
            .into_iter()
            .map(|a| OrientArm {
                axis: match a.axis {
                    orient::Axis::X => OrientAxis::X,
                    orient::Axis::Y => OrientAxis::Y,
                    orient::Axis::Z => OrientAxis::Z,
                },
                positive: a.positive,
                end: a.end.into(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inertia_stops_and_reports_no_next_speed() {
        let mut v = Some(LookInertia {
            vyaw: 300.0,
            vpitch: 0.0,
        });
        let mut steps = 0;
        let mut total = 0.0;
        while let Some(now) = v {
            let step = look_inertia_step(now, 1.0 / 60.0);
            total += step.travelled.dyaw;
            v = step.next;
            steps += 1;
            assert!(steps < 1000);
        }
        assert!(total > 0.0);
    }

    #[test]
    fn a_drag_gives_angles_and_a_release_speed() {
        let drag = LookDrag::begin(0.0, 0.0);
        assert_eq!(drag.moved(0.0, 0.0, 0.0, 90.0, 1920.0, 1080.0), None);
        for i in 1..=10 {
            let t = f64::from(i) * 0.01;
            let angles = drag
                .moved(f64::from(i) * 20.0, 0.0, t, 90.0, 1920.0, 1080.0)
                .unwrap();
            assert!(angles.dyaw < 0.0);
        }
        assert!(drag.release(0.105).is_some());
    }

    #[test]
    fn the_scene_has_two_rings_and_six_arms() {
        let scene = orient_scene(10.0, 20.0, 0.0);
        assert_eq!(scene.horizon.len(), orient::RING_SEGMENTS + 1);
        assert_eq!(scene.meridian.len(), orient::RING_SEGMENTS + 1);
        assert_eq!(scene.arms.len(), 6);
    }
}
