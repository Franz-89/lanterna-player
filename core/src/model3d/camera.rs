//! Orbit camera of the 3D viewer: pure maths, shared by the three apps.
//!
//! The camera turns around a target point like a turntable. Yaw is measured around the model's up
//! axis (0 = looking at the front of the model, positive = the eye moves to the right), pitch is the
//! elevation above the horizon. A Y-up model has its front on +Z, a Z-up one on -Y. Pointers are
//! viewport pixels with the origin at the top left; steps are wheel notches or key presses, positive
//! zooming in.

use crate::model3d::math::{self, DepthRange, Mat4, Vec3};
use crate::model3d::scene::{Bounds, UpAxis};
use crate::video360::look::{self, Inertia, Sample};

/// Vertical field of view, degrees.
pub const FOV_Y_DEG: f64 = 45.0;
/// Yaw and pitch of the default view: from the front, a little to the right and above.
pub const HOME_YAW_DEG: f64 = 30.0;
pub const HOME_PITCH_DEG: f64 = 20.0;
/// Pitch stays this far from the poles so the view never flips.
pub const PITCH_LIMIT_DEG: f64 = 85.0;
/// Free space around the model in the fitted view, as a factor on the size of its box on screen
/// (1.08 = 8 %).
pub const FIT_MARGIN: f64 = 1.08;
/// Dragging a full viewport width turns the model this far.
pub const DRAG_DEG_PER_WIDTH: f64 = 180.0;
/// Closest and farthest distance to the target, in model radii (the far limit also grows with the fitted distance).
pub const MIN_DISTANCE_RADII: f64 = 0.1;
pub const MAX_DISTANCE_RADII: f64 = 20.0;
/// Panning cannot move the target farther than this from the model centre, in radii.
pub const MAX_PAN_RADII: f64 = 5.0;
/// Duration of the animated reset, seconds.
pub const RESET_SECONDS: f64 = 0.25;
/// Near plane lower bound and the margin around the model sphere for near and far, in radii.
const NEAR_FLOOR_RADII: f64 = 0.001;
const DEPTH_MARGIN_RADII: f64 = 1.5;
/// Drag samples kept for the release speed.
const MAX_SAMPLES: usize = 16;
/// Smallest radius and largest radius or centre coordinate a model can have in the camera. Smaller
/// and larger models are framed as if they were these.
const MIN_RADIUS: f64 = 1e-30;
const MAX_EXTENT: f64 = 1e30;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    target: Vec3,
    yaw: f64,
    pitch: f64,
    distance: f64,
}

#[derive(Clone, Copy, Debug)]
struct Reset {
    from: Pose,
    /// Yaw change along the shortest way, degrees.
    dyaw: f64,
    elapsed: f64,
}

#[derive(Clone, Debug)]
pub struct OrbitCamera {
    up_axis: UpAxis,
    /// Centre and radius of the model's bounding sphere.
    center: Vec3,
    radius: f64,
    /// Half the size of the bounding box along each world axis; the fit frames its corners.
    half_extent: Vec3,
    pose: Pose,
    home: Pose,
    fov_y: f64,
    samples: Vec<Sample>,
    inertia: Option<Inertia>,
    reset: Option<Reset>,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self::new(&Bounds::default(), UpAxis::Y, 1.0)
    }
}

/// An aspect ratio the maths can use: anything that is not a positive finite number is square.
fn sane_aspect(aspect: f64) -> f64 {
    if aspect.is_finite() && aspect > 1e-6 {
        aspect
    } else {
        1.0
    }
}

/// Wraps degrees into (-180, 180].
fn wrap_deg(a: f64) -> f64 {
    let w = (a + 180.0).rem_euclid(360.0) - 180.0;
    if w == -180.0 { 180.0 } else { w }
}

impl OrbitCamera {
    /// A camera framing `bounds` (an empty scene gets a unit sphere at the origin).
    pub fn new(bounds: &Bounds, up: UpAxis, aspect: f64) -> Self {
        let mut cam = OrbitCamera {
            up_axis: up,
            center: Vec3::ZERO,
            radius: 1.0,
            half_extent: Vec3::ZERO,
            pose: Pose {
                target: Vec3::ZERO,
                yaw: 0.0,
                pitch: 0.0,
                distance: 1.0,
            },
            home: Pose {
                target: Vec3::ZERO,
                yaw: 0.0,
                pitch: 0.0,
                distance: 1.0,
            },
            fov_y: FOV_Y_DEG.to_radians(),
            samples: Vec::new(),
            inertia: None,
            reset: None,
        };
        cam.fit(bounds, up, aspect);
        cam
    }

    /// Frames the bounding box of `bounds` from the default view with a margin and makes that view the reset target.
    /// Call it when a model is opened and when the up axis is known.
    pub fn fit(&mut self, bounds: &Bounds, up: UpAxis, aspect: f64) {
        // The sphere is kept inside what `f32` matrices can hold, however extreme the file: a tiny
        // model is framed at its own size, a huge one at the largest size that stays finite.
        let radius = bounds.radius_f64();
        self.up_axis = up;
        let center = bounds
            .center()
            .map(|c| f64::from(c).clamp(-MAX_EXTENT, MAX_EXTENT));
        self.center = if center.iter().all(|c| c.is_finite()) {
            Vec3::new(center[0], center[1], center[2])
        } else {
            Vec3::ZERO
        };
        self.radius = if radius.is_finite() && radius > 0.0 {
            radius.clamp(MIN_RADIUS, MAX_EXTENT)
        } else {
            1.0
        };
        let half = |k: usize| {
            let h = 0.5 * (f64::from(bounds.max[k]) - f64::from(bounds.min[k]));
            if h.is_finite() {
                h.clamp(0.0, MAX_EXTENT)
            } else {
                0.0
            }
        };
        self.half_extent = Vec3::new(half(0), half(1), half(2));
        self.home = Pose {
            target: self.center,
            yaw: HOME_YAW_DEG,
            pitch: HOME_PITCH_DEG,
            distance: self.fitted_distance(aspect),
        };
        self.pose = self.home;
        self.samples.clear();
        self.inertia = None;
        self.reset = None;
    }

    /// Distance at which the eight corners of the bounding box, seen from the default view, fit a
    /// viewport of `aspect` (width / height) with the margin: perspective-correct on both axes, the
    /// target stays the centre of the box. The sphere only decides the limits and the depth planes.
    fn fitted_distance(&self, aspect: f64) -> f64 {
        let tan_v = (self.fov_y / 2.0).tan();
        let tan_h = tan_v * sane_aspect(aspect);
        let back = self.back_at(HOME_YAW_DEG, HOME_PITCH_DEG);
        let (right, up) = Self::axes_of(back, self.up());
        let h = self.half_extent;
        let mut distance: f64 = 0.0;
        for sx in [-1.0, 1.0] {
            for sy in [-1.0, 1.0] {
                for sz in [-1.0, 1.0] {
                    let d = Vec3::new(h.x * sx, h.y * sy, h.z * sz);
                    let need = d.dot(back)
                        + FIT_MARGIN * (d.dot(up).abs() / tan_v).max(d.dot(right).abs() / tan_h);
                    distance = distance.max(need);
                }
            }
        }
        // Never closer than the sphere's own radius, and the sphere fit when the box is unusable.
        let sphere = self.radius / (self.fov_y / 2.0).sin().min(tan_h.atan().sin()) * FIT_MARGIN;
        if distance.is_finite() && distance > 0.0 {
            distance.max(self.radius * 1.1).min(sphere)
        } else {
            sphere
        }
    }

    /// Frames the model for a viewport of `aspect` (width / height) after it changed shape: the fitted
    /// view and so the reset target change, and a camera that still stands at the fitted view follows
    /// it. A camera the user moved keeps its direction and target and its distance changes by the same
    /// ratio as the fitted one, so the model keeps its relative size in the new shape and is not cut.
    pub fn refit(&mut self, aspect: f64) {
        let old = self.home;
        self.home.distance = self.fitted_distance(aspect);
        if self.pose == old && self.reset.is_none() && self.inertia.is_none() {
            self.pose = self.home;
            return;
        }
        let ratio = self.home.distance / old.distance;
        if ratio.is_finite() && ratio > 0.0 {
            let (min, max) = self.distance_limits();
            self.pose.distance = (self.pose.distance * ratio).clamp(min, max);
            if let Some(r) = &mut self.reset {
                r.from.distance *= ratio;
            }
        }
    }

    /// Turns around the up axis by `degrees` (positive moves the eye to the right) without ending a
    /// running animation: the slow turntable of the viewer.
    pub fn spin(&mut self, degrees: f64) {
        self.turn(degrees, 0.0);
    }

    pub fn target(&self) -> [f32; 3] {
        self.pose.target.to_f32()
    }

    pub fn yaw_degrees(&self) -> f64 {
        self.pose.yaw
    }

    pub fn pitch_degrees(&self) -> f64 {
        self.pose.pitch
    }

    pub fn distance(&self) -> f64 {
        self.pose.distance
    }

    /// The distance of the fitted view, where a reset ends.
    pub fn home_distance(&self) -> f64 {
        self.home.distance
    }

    fn up(&self) -> Vec3 {
        match self.up_axis {
            UpAxis::Y => Vec3::new(0.0, 1.0, 0.0),
            UpAxis::Z => Vec3::new(0.0, 0.0, 1.0),
        }
    }

    /// Unit vector from the target to the eye.
    fn back(&self) -> Vec3 {
        self.back_at(self.pose.yaw, self.pose.pitch)
    }

    /// Unit vector from the target to the eye for a yaw and a pitch in degrees.
    fn back_at(&self, yaw: f64, pitch: f64) -> Vec3 {
        let (right, front) = match self.up_axis {
            UpAxis::Y => (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)),
            UpAxis::Z => (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, -1.0, 0.0)),
        };
        let (sy, cy) = yaw.to_radians().sin_cos();
        let (sp, cp) = pitch.to_radians().sin_cos();
        (right * (cp * sy) + front * (cp * cy) + self.up() * sp).normalized()
    }

    fn eye(&self) -> Vec3 {
        self.pose.target + self.back() * self.pose.distance
    }

    /// Screen right and screen up, as world vectors.
    fn screen_axes(&self) -> (Vec3, Vec3) {
        Self::axes_of(self.back(), self.up())
    }

    fn axes_of(back: Vec3, up: Vec3) -> (Vec3, Vec3) {
        let forward = -back;
        let right = forward.cross(up).normalized();
        (right, right.cross(forward))
    }

    pub fn eye_position(&self) -> [f32; 3] {
        self.eye().to_f32()
    }

    pub fn view_matrix(&self) -> Mat4 {
        math::look_at(self.eye(), self.pose.target, self.up())
    }

    /// Distances of the near and far planes. They bracket the model's bounding sphere seen from the
    /// eye, with 1.5 radii of slack, so nothing is clipped wherever the target was panned to; near
    /// never drops below a thousandth of the radius, which keeps the depth buffer precise.
    pub fn near_far(&self) -> (f64, f64) {
        let dc = (self.eye() - self.center).length();
        let slack = self.radius * DEPTH_MARGIN_RADII;
        let near = (dc - slack).max(self.radius * NEAR_FLOOR_RADII);
        let far = (dc + slack).max(near * 2.0);
        (near, far)
    }

    pub fn projection_matrix(&self, aspect: f64, depth: DepthRange) -> Mat4 {
        let (near, far) = self.near_far();
        math::perspective(self.fov_y, sane_aspect(aspect), near, far, depth)
    }

    fn distance_limits(&self) -> (f64, f64) {
        (
            self.radius * MIN_DISTANCE_RADII,
            (self.radius * MAX_DISTANCE_RADII).max(self.home.distance * 3.0),
        )
    }

    fn cancel_animation(&mut self) {
        self.reset = None;
        self.inertia = None;
    }

    fn turn(&mut self, dyaw: f64, dpitch: f64) -> bool {
        let finite = |a: f64| if a.is_finite() { a } else { 0.0 };
        let (dyaw, dpitch) = (finite(dyaw), finite(dpitch));
        self.pose.yaw = wrap_deg(self.pose.yaw + dyaw);
        let pitch = (self.pose.pitch + dpitch).clamp(-PITCH_LIMIT_DEG, PITCH_LIMIT_DEG);
        let clamped = pitch != self.pose.pitch + dpitch;
        self.pose.pitch = pitch;
        clamped
    }

    /// Starts a drag: stops any coasting or reset and forgets the previous samples.
    pub fn begin_drag(&mut self) {
        self.cancel_animation();
        self.samples.clear();
    }

    /// Turntable rotation for a pointer move of `(dx, dy)` pixels; the model follows the pointer
    /// and a drag across the whole viewport width turns it 180 degrees.
    pub fn orbit_drag(&mut self, dx_px: f64, dy_px: f64, viewport_w: f64, _viewport_h: f64) {
        self.reset = None;
        // Square pixels: the same degrees per pixel in both directions.
        let (dyaw, dpitch) =
            look::drag_to_angles(dx_px, dy_px, DRAG_DEG_PER_WIDTH, viewport_w, viewport_w);
        self.turn(dyaw, dpitch);
    }

    /// Like [`orbit_drag`](Self::orbit_drag), and records the move at time `t` (seconds) for the
    /// release speed.
    pub fn orbit_drag_at(
        &mut self,
        dx_px: f64,
        dy_px: f64,
        viewport_w: f64,
        viewport_h: f64,
        t: f64,
    ) {
        let before = (self.pose.yaw, self.pose.pitch);
        self.orbit_drag(dx_px, dy_px, viewport_w, viewport_h);
        if !t.is_finite() {
            return;
        }
        let dyaw = wrap_deg(self.pose.yaw - before.0);
        self.samples.push(Sample {
            t,
            dyaw,
            dpitch: self.pose.pitch - before.1,
        });
        if self.samples.len() > MAX_SAMPLES {
            self.samples.remove(0);
        }
    }

    /// Ends a drag at time `now`; the model keeps turning when the pointer was moving.
    pub fn release(&mut self, now: f64) {
        self.inertia = Inertia::from_release(&self.samples, now).filter(|_| now.is_finite());
        self.samples.clear();
    }

    /// Moves the target in the view plane so the point under the pointer follows the pointer.
    pub fn pan_drag(&mut self, dx_px: f64, dy_px: f64, viewport: (f64, f64)) {
        self.cancel_animation();
        if viewport.1 <= 0.0 || !viewport.1.is_finite() || !dx_px.is_finite() || !dy_px.is_finite()
        {
            return;
        }
        let per_px = 2.0 * self.pose.distance * (self.fov_y / 2.0).tan() / viewport.1;
        let (right, up) = self.screen_axes();
        let target = self.pose.target - right * (dx_px * per_px) + up * (dy_px * per_px);
        self.set_target_clamped(target);
    }

    fn set_target_clamped(&mut self, target: Vec3) {
        let off = target - self.center;
        let max = self.radius * MAX_PAN_RADII;
        self.pose.target = if off.length() > max {
            self.center + off.normalized() * max
        } else {
            target
        };
    }

    /// Dollies by `look::ZOOM_STEP` per step towards the point under the pointer (on the plane
    /// through the target), so that point stays under the pointer. The distance is limited to
    /// 0.1 to 20 model radii (more for a very narrow viewport).
    pub fn zoom_at(&mut self, steps: f64, pointer_px: (f64, f64), viewport: (f64, f64)) {
        self.cancel_animation();
        let finite = [viewport.0, viewport.1, pointer_px.0, pointer_px.1, steps]
            .iter()
            .all(|v| v.is_finite());
        if viewport.0 <= 0.0 || viewport.1 <= 0.0 || !finite {
            return;
        }
        let (min, max) = self.distance_limits();
        let d = self.pose.distance;
        let d2 = (d / look::ZOOM_STEP.powf(steps)).clamp(min, max);
        let nx = 2.0 * pointer_px.0 / viewport.0 - 1.0;
        let ny = 1.0 - 2.0 * pointer_px.1 / viewport.1;
        let half_h = d * (self.fov_y / 2.0).tan();
        let half_w = half_h * viewport.0 / viewport.1;
        let (right, up) = self.screen_axes();
        let forward = -self.back();
        // Ray from the eye through the pointer, reaching the target plane at the point P.
        let to_p = forward * d + right * (nx * half_w) + up * (ny * half_h);
        let eye = self.eye() + to_p * (1.0 - d2 / d);
        self.pose.distance = d2;
        self.set_target_clamped(eye + forward * d2);
    }

    /// Turns by whole key steps of `look::KEY_STEP_DEG`: positive yaw moves the eye to the right,
    /// positive pitch moves it up.
    pub fn key_orbit(&mut self, dyaw_steps: f64, dpitch_steps: f64) {
        self.cancel_animation();
        self.turn(
            dyaw_steps * look::KEY_STEP_DEG,
            dpitch_steps * look::KEY_STEP_DEG,
        );
    }

    /// Jumps to the fitted view.
    pub fn reset(&mut self) {
        self.cancel_animation();
        self.pose = self.home;
    }

    /// Starts an eased return to the fitted view (yaw takes the shortest way round).
    pub fn reset_animated(&mut self) {
        self.cancel_animation();
        let dyaw = wrap_deg(self.home.yaw - self.pose.yaw);
        self.reset = Some(Reset {
            from: self.pose,
            dyaw,
            elapsed: 0.0,
        });
    }

    /// True while a reset or the coasting after a drag is running; keep calling [`tick`](Self::tick).
    pub fn is_animating(&self) -> bool {
        self.reset.is_some() || self.inertia.is_some()
    }

    /// Advances the animations by `dt` seconds. Returns true when the view changed (redraw).
    pub fn tick(&mut self, dt: f64) -> bool {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        if let Some(mut r) = self.reset {
            r.elapsed += dt.max(0.0);
            let t = (r.elapsed / RESET_SECONDS).min(1.0);
            if t >= 1.0 {
                self.pose = self.home;
                self.reset = None;
            } else {
                let e = t * t * (3.0 - 2.0 * t);
                self.pose = Pose {
                    target: r.from.target + (self.home.target - r.from.target) * e,
                    yaw: wrap_deg(r.from.yaw + r.dyaw * e),
                    pitch: r.from.pitch + (self.home.pitch - r.from.pitch) * e,
                    distance: r.from.distance * (self.home.distance / r.from.distance).powf(e),
                };
                self.reset = Some(r);
            }
            return true;
        }
        if let Some(mut inertia) = self.inertia {
            let (dyaw, dpitch) = inertia.step(dt);
            let clamped = self.turn(dyaw, dpitch);
            if clamped {
                inertia.vpitch = 0.0;
            }
            self.inertia = inertia.is_moving().then_some(inertia);
            return dyaw != 0.0 || dpitch != 0.0;
        }
        false
    }
}

#[cfg(test)]
mod tests;
