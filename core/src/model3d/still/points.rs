//! The points of a cloud in the still picture: small squares with depth, drawn after the opaque
//! triangles. A prefix of the points is enough for a small picture (the stored order is even, see
//! `points/order.rs`), each square grown so the surface stays closed.

use rayon::prelude::*;

use super::raster::{Band, clip_of};
use super::shade::{Shader, V3};
use super::texels::decode_srgb;
use super::{SUPERSAMPLE, encode};
use crate::model3d::{ModelFrame, ModelLayer, Point, SPREAD_ABOVE, Scene, ramp_level};

/// The most a point takes of the picture, in picture pixels (a thumbnail is small).
const MAX_PIXELS: f32 = 6.0;
/// The least, as in the viewer.
const MIN_PIXELS: f32 = 1.5;

/// A point on the screen: the samples it covers, its depth and its encoded colour.
pub(super) struct Splat {
    x: [i32; 2],
    y: [i32; 2],
    z: f32,
    rgb: [f32; 3],
}

/// The splats of the first points of the scene, in a picture of `width` x `height` samples.
pub(super) fn splats(
    scene: &Scene,
    frame: &ModelFrame,
    shader: &Shader,
    (width, height): (i32, i32),
) -> Vec<Splat> {
    let total = scene.points.len();
    let count = total.min(SPREAD_ABOVE);
    if count == 0 {
        return Vec::new();
    }
    let grow = (total as f32 / count as f32).sqrt();
    let view_proj = shader.view_proj();
    let pixels_per_unit = frame.projection[5].abs() * 0.5 * height as f32;
    let samples = SUPERSAMPLE as f32;
    let clay = if frame.layers.contains(ModelLayer::Color) {
        Ok(())
    } else {
        Err(&scene.cloud.ramp)
    };
    let eye = shader.eye();
    scene.points[..count]
        .par_iter()
        .filter_map(|p| {
            let clip = clip_of(&view_proj, p.position);
            if clip[3].is_nan() || clip[3] <= 1e-9 {
                return None;
            }
            let inv = 1.0 / clip[3];
            let size = (scene.cloud.size * grow * pixels_per_unit / clip[3] as f32)
                .clamp(MIN_PIXELS, MAX_PIXELS)
                * samples;
            let sx = ((clip[0] * inv * 0.5 + 0.5) * f64::from(width)) as f32;
            let sy = ((0.5 - clip[1] * inv * 0.5) * f64::from(height)) as f32;
            let half = 0.5 * size;
            // The samples whose centre lies inside the square.
            let span = |c: f32, limit: i32| {
                let lo = (c - half - 0.5).ceil().max(0.0);
                let hi = (c + half - 0.5).floor().min((limit - 1) as f32);
                (lo.is_finite() && hi.is_finite() && lo <= hi).then_some([lo as i32, hi as i32])
            };
            Some(Splat {
                x: span(sx, width)?,
                y: span(sy, height)?,
                z: (clip[2] * inv) as f32,
                rgb: encoded(shader, p, eye, clay),
            })
        })
        .collect()
}

/// The encoded colour of a point: its colour as it is, or lit like a mesh when it has a normal.
/// With the Colour layer off (`clay` holds the cloud's ramp) it is grey clay, or the ramp when it
/// has no normal.
fn encoded(shader: &Shader, p: &Point, eye: V3, clay: Result<(), &[f32; 4]>) -> [f32; 3] {
    let mut albedo: V3 = match clay {
        Ok(()) => std::array::from_fn(|k| decode_srgb(p.color[k])),
        Err(_) if p.has_normal() => [0.6; 3],
        Err(ramp) => {
            let t: f32 = (0..3).map(|k| p.position[k] * ramp[k]).sum::<f32>() + ramp[3];
            [decode_srgb((ramp_level(t) * 255.0 + 0.5) as u8); 3]
        }
    };
    if p.has_normal() {
        let to_eye: V3 = std::array::from_fn(|k| eye[k] - p.position[k]);
        let len = to_eye.iter().map(|c| c * c).sum::<f32>().sqrt().max(1e-30);
        let v = to_eye.map(|c| c / len);
        let mut n = p.unit_normal();
        let facing: f32 = (0..3).map(|k| n[k] * v[k]).sum();
        if facing < 0.0 {
            n = n.map(|c| -c);
        }
        albedo = shader.light(albedo, n, v, (0.0, 1.0), [0.0; 3]);
    }
    albedo.map(|c| f32::from(encode(c)))
}

impl Band {
    /// Draws the splats that reach this band: depth test, depth write, the colour as it is.
    pub(super) fn draw_points(&mut self, splats: &[Splat]) {
        let (y0, y1) = (self.y0, self.y0 + self.rows);
        for s in splats.iter().filter(|s| s.y[0] < y1 && s.y[1] >= y0) {
            for y in s.y[0].max(y0)..=s.y[1].min(y1 - 1) {
                let row = (y - y0) as usize * self.width;
                for x in s.x[0]..=s.x[1] {
                    let i = row + x as usize;
                    if s.z < self.depth[i] {
                        self.depth[i] = s.z;
                        self.color[i] = s.rgb;
                    }
                }
            }
        }
    }
}
