//! The size a point is drawn with, from the density of the cloud.
//!
//! The median distance to the nearest neighbour is measured on a sample of a few thousand points
//! (a hashed grid, so the cost does not depend on the size of the cloud), then scaled to the
//! density of the whole cloud. The median ignores outliers, and the grid cell follows the sample's
//! own extent (1st to 99th percentile), so a few stray points do not stretch it.

use std::collections::HashMap;

use super::Point;
use crate::model3d::scene::Bounds;

/// Points of the sample.
const SAMPLE: usize = 4096;
/// A point is drawn this many times wider than the median distance to its nearest neighbour:
/// a scan is more regular than random points, but its holes must still close.
const SPACING_FACTOR: f32 = 2.2;

fn percentile_extent(sample: &[[f32; 3]]) -> f32 {
    let mut diagonal = 0.0f32;
    for k in 0..3 {
        let mut axis: Vec<f32> = sample.iter().map(|p| p[k]).collect();
        axis.sort_by(f32::total_cmp);
        let at = |q: f32| axis[((axis.len() - 1) as f32 * q) as usize];
        let width = at(0.99) - at(0.01);
        diagonal += width * width;
    }
    diagonal.sqrt()
}

/// Distance to the nearest other point of the sample for every point whose neighbour lies within
/// one cell, with cells of edge `cell`.
fn nearest(sample: &[[f32; 3]], cell: f32) -> Vec<f32> {
    let key = |p: &[f32; 3]| [0, 1, 2].map(|k| (p[k] / cell).floor() as i32);
    let mut grid: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    for (i, p) in sample.iter().enumerate() {
        grid.entry(key(p)).or_default().push(i as u32);
    }
    let mut found = Vec::new();
    for (i, p) in sample.iter().enumerate() {
        let c = key(p);
        let mut best = f32::INFINITY;
        for (dx, dy, dz) in
            (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| (x, y, z))))
        {
            let Some(cell_points) = grid.get(&[c[0] + dx, c[1] + dy, c[2] + dz]) else {
                continue;
            };
            for &j in cell_points.iter().filter(|&&j| j as usize != i) {
                let q = sample[j as usize];
                let d2: f32 = (0..3).map(|k| (p[k] - q[k]) * (p[k] - q[k])).sum();
                // Two copies of one point say nothing about the spacing.
                if d2 > 0.0 {
                    best = best.min(d2);
                }
            }
        }
        if best <= cell * cell {
            found.push(best.sqrt());
        }
    }
    found
}

/// The diameter to draw the points of `points` with, in world units.
pub(super) fn point_size(points: &[Point], bounds: &Bounds) -> f32 {
    let n = points.len();
    let stride = (n / SAMPLE).max(1);
    let sample: Vec<[f32; 3]> = points
        .iter()
        .step_by(stride)
        .map(|p| p.position)
        .filter(|p| p.iter().all(|c| c.is_finite()))
        .collect();
    // What to fall back on: the cloud spread over a surface of its own extent.
    let fallback =
        (2.0 * bounds.radius() / (n as f32).sqrt().max(1.0) * 1.5).max(f32::MIN_POSITIVE);
    if sample.len() < 8 {
        return fallback;
    }
    let extent = percentile_extent(&sample);
    if !(extent > 0.0 && extent.is_finite()) {
        return fallback;
    }
    // A cell that holds a few points of a surface sample to begin with, then wider until most
    // points have a neighbour inside it.
    let mut cell = 0.5 * extent / (sample.len() as f32).sqrt();
    for _ in 0..24 {
        let mut found = nearest(&sample, cell);
        if found.len() * 10 >= sample.len() * 9 {
            found.sort_by(f32::total_cmp);
            let median = found[found.len() / 2];
            let density = (sample.len() as f32 / n as f32).sqrt();
            return (SPACING_FACTOR * median * density).max(f32::MIN_POSITIVE);
        }
        cell *= 1.6;
    }
    fallback
}
