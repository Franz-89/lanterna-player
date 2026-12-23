//! Point clouds: the points of a scene, what a loader hands over, and what the scene makes of them
//! (bounds, a point size from the density, an even order, a grey ramp when the file has nothing to
//! show).
//!
//! The renderers draw every point as a small camera-facing quad (`point_vs` in `model.wgsl`), so
//! the layout of [`Point`] is the layout of the instance buffer: position, colour, normal.

mod order;
mod size;
#[cfg(test)]
mod tests;

use rayon::prelude::*;

use super::scene::{Bounds, Scene, UpAxis};

pub(crate) use order::spread;

/// Clouds with more points than this are drawn in part while the camera moves.
pub const MOVING_BUDGET: usize = 3_000_000;
/// Clouds with more points than this have their points in an even order (see [`order`]): a prefix of
/// this many is what the still picture draws, and what a moving camera draws is longer.
pub const SPREAD_ABOVE: usize = 1_000_000;
/// Most points a scene holds (their buffer is below 512 MiB).
pub const MAX_POINTS: usize = 1 << 25;

/// One point: 20 bytes, the layout of the GPU instance buffer.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub position: [f32; 3],
    /// sRGB RGBA like [`Vertex::color`].
    pub color: [u8; 4],
    /// Unit normal as signed bytes (127 is 1); `w` is 0 when the point has no normal.
    pub normal: [i8; 4],
}

const _: () = assert!(size_of::<Point>() == 20);

impl Point {
    pub const GREY: [u8; 4] = [200, 200, 200, 255];

    /// A point; a normal that is not finite or has no length is left out.
    pub fn new(position: [f32; 3], color: [u8; 4], normal: Option<[f32; 3]>) -> Self {
        let mut packed = [0i8; 4];
        if let Some([x, y, z]) = normal {
            let len = (x * x + y * y + z * z).sqrt();
            if len.is_finite() && len > 1e-20 {
                for (out, v) in packed.iter_mut().zip([x, y, z]) {
                    *out = (v / len * 127.0).round() as i8;
                }
                packed[3] = 127;
            }
        }
        Self {
            position,
            color,
            normal: packed,
        }
    }

    pub fn has_normal(&self) -> bool {
        self.normal[3] != 0
    }

    /// The normal as three floats; the zero vector when there is none.
    pub fn unit_normal(&self) -> [f32; 3] {
        if self.has_normal() {
            std::array::from_fn(|k| f32::from(self.normal[k]) / 127.0)
        } else {
            [0.0; 3]
        }
    }
}

/// What the scene knows about its cloud as a whole.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CloudInfo {
    /// The diameter a point is drawn with, in world units, when the cloud is drawn whole.
    pub size: f32,
    /// The file has colours for its points (the ramp of a bare cloud is not one).
    pub colors: bool,
}

/// The points a loader found, before the scene adopts them.
#[derive(Default)]
pub(crate) struct PointsBuild {
    pub points: Vec<Point>,
    pub colors: bool,
    pub normals: bool,
}

impl PointsBuild {
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Takes the points into `scene`: bounds, a ramp when nothing else shows the shape, the size
    /// from the density, the even order.
    pub fn attach(mut self, scene: &mut Scene, has_triangles: bool) {
        if self.points.is_empty() {
            return;
        }
        let cloud = Bounds::from_points(&self.points);
        scene.bounds = if has_triangles {
            scene.bounds.union(&cloud)
        } else {
            cloud
        };
        if !self.colors && !self.normals {
            ramp(&mut self.points, &cloud, scene.up);
        }
        scene.cloud = CloudInfo {
            size: size::point_size(&self.points, &cloud),
            colors: self.colors,
        };
        scene.points = spread(self.points);
    }
}

/// A soft grey along the up axis, so the shape of a cloud without colours and normals reads.
fn ramp(points: &mut [Point], bounds: &Bounds, up: UpAxis) {
    let axis = match up {
        UpAxis::Y => 1,
        UpAxis::Z => 2,
    };
    let (low, span) = (
        bounds.min[axis],
        (bounds.max[axis] - bounds.min[axis]).max(1e-30),
    );
    points.par_chunks_mut(1 << 16).for_each(|chunk| {
        for p in chunk {
            let t = ((p.position[axis] - low) / span).clamp(0.0, 1.0);
            let grey = (110.0 + 120.0 * t) as u8;
            p.color = [grey, grey, grey, 255];
        }
    });
}

impl Bounds {
    /// The box around the points that have finite positions; a zero box when there are none.
    pub fn from_points(points: &[Point]) -> Self {
        const CHUNK: usize = 1 << 16;
        let empty = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        let chunk = |ps: &[Point]| {
            let mut acc = empty;
            for p in ps
                .iter()
                .filter(|p| p.position.iter().all(|c| c.is_finite()))
            {
                for k in 0..3 {
                    acc.0[k] = acc.0[k].min(p.position[k]);
                    acc.1[k] = acc.1[k].max(p.position[k]);
                }
            }
            acc
        };
        let (min, max) = points.par_chunks(CHUNK).map(chunk).reduce(
            || empty,
            |a, b| {
                (
                    std::array::from_fn(|k| a.0[k].min(b.0[k])),
                    std::array::from_fn(|k| a.1[k].max(b.1[k])),
                )
            },
        );
        if min[0] > max[0] {
            Self::default()
        } else {
            Self { min, max }
        }
    }

    /// The box around both.
    pub fn union(&self, other: &Self) -> Self {
        Self {
            min: std::array::from_fn(|k| self.min[k].min(other.min[k])),
            max: std::array::from_fn(|k| self.max[k].max(other.max[k])),
        }
    }
}

/// How many points a draw takes of `total` and how much larger each is drawn so the surface stays
/// closed: all of them at rest, a prefix of at most [`MOVING_BUDGET`] while the camera moves.
pub fn drawn(total: usize, moving: bool) -> (usize, f32) {
    let count = if moving {
        total.min(MOVING_BUDGET)
    } else {
        total
    };
    let grow = if count == 0 {
        1.0
    } else {
        (total as f32 / count as f32).sqrt()
    };
    (count, grow)
}

impl Scene {
    /// True when the scene has triangles to draw.
    pub fn has_triangles(&self) -> bool {
        self.indices.len() >= 3 && !self.vertices.is_empty()
    }

    pub fn point_count(&self) -> usize {
        self.points.len()
    }
}
