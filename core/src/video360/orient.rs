//! The numbers behind the 360 orientation sphere, the round widget that shows the three world axes as
//! the viewer sees them. The world is turned by the current view and seen from outside along the line of
//! sight, like an object in front of the viewer: looking up shows it from below, looking down from above.
//! Painting is up to each app; this is the geometry and the plan of shapes to paint (`plan`).

use std::f64::consts::TAU;

mod plan;
pub use plan::{Ink, Shape, plan};

/// Steps round one great circle (and the rim) of the sphere.
pub const RING_SEGMENTS: usize = 72;

/// A world vector as the viewer sees it: `x` to the right, `y` up and `z` towards the viewer
/// (positive is the near half of the sphere, negative the far half, where the view points).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// A world axis: X to the right of the video, Y up, Z its front (yaw 0, pitch 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    fn vector(self) -> [f64; 3] {
        match self {
            Axis::X => [1.0, 0.0, 0.0],
            Axis::Y => [0.0, 1.0, 0.0],
            Axis::Z => [0.0, 0.0, 1.0],
        }
    }
}

/// One half of an axis, as the viewer sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arm {
    pub axis: Axis,
    /// The half that points along the axis (the other one is drawn as a short faint stub).
    pub positive: bool,
    pub end: Seen,
}

/// Orthographic view of the world vector `v` from a camera turned by `yaw`, `pitch` and `roll`
/// (degrees). This is the inverse of the rotations the shader applies to a ray (roll about the line of
/// sight, then pitch, then yaw), with the depth turned from "ahead" to "towards the viewer".
pub fn project(yaw: f64, pitch: f64, roll: f64, v: [f64; 3]) -> Seen {
    let [mut x, mut y, mut z] = v;
    let (sy, cy) = yaw.to_radians().sin_cos();
    (x, z) = (cy * x - sy * z, sy * x + cy * z);
    let (sp, cp) = pitch.to_radians().sin_cos();
    (y, z) = (cp * y - sp * z, sp * y + cp * z);
    let (sr, cr) = roll.to_radians().sin_cos();
    (x, y) = (cr * x - sr * y, sr * x + cr * y);
    Seen { x, y, z: -z }
}

fn circle(yaw: f64, pitch: f64, roll: f64, point: impl Fn(f64) -> [f64; 3]) -> Vec<Seen> {
    (0..=RING_SEGMENTS)
        .map(|i| {
            project(
                yaw,
                pitch,
                roll,
                point(i as f64 / RING_SEGMENTS as f64 * TAU),
            )
        })
        .collect()
}

/// The points of the horizon (the equator) as seen: `RING_SEGMENTS + 1` points of a closed curve.
pub fn horizon(yaw: f64, pitch: f64, roll: f64) -> Vec<Seen> {
    circle(yaw, pitch, roll, |t| [t.cos(), 0.0, t.sin()])
}

/// The points of the meridian through the front and the top as seen.
pub fn meridian(yaw: f64, pitch: f64, roll: f64) -> Vec<Seen> {
    circle(yaw, pitch, roll, |t| [0.0, t.sin(), t.cos()])
}

/// The six axis halves as seen, the farthest first (the drawing order).
pub fn arms(yaw: f64, pitch: f64, roll: f64) -> Vec<Arm> {
    let mut arms = Vec::with_capacity(6);
    for axis in [Axis::X, Axis::Y, Axis::Z] {
        let v = axis.vector();
        arms.push(Arm {
            axis,
            positive: true,
            end: project(yaw, pitch, roll, v),
        });
        arms.push(Arm {
            axis,
            positive: false,
            end: project(yaw, pitch, roll, v.map(|c| -c)),
        });
    }
    arms.sort_by(|a, b| a.end.z.total_cmp(&b.end.z));
    arms
}

#[cfg(test)]
mod tests;
