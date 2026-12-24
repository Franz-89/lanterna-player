//! The rasteriser: triangles to snapped screen triangles (with clipping), and the walk over the
//! samples of a band.
//!
//! - Triangles are clipped in clip space against the near plane and a guard band eight screens wide
//!   (only a triangle that crosses one is cut; in the default view none does), so every coordinate
//!   that reaches the integer stage is bounded.
//! - Corners are snapped to 1/256 of a sample and edge functions are exact `i64`, with the top-left
//!   fill rule: neighbours never overlap or leave a hole, and no float rounding decides coverage.
//! - A band is a strip of sample rows with its own depth, id and colour buffers; the triangles of a
//!   batch are visited in index order, so a sample's result does not depend on how bands run.

use rayon::prelude::*;

use super::Scene;
use super::shade::Shader;
use crate::model3d::plan::Run;

/// Sample rows in a band (even, so a band holds whole picture rows).
pub(super) const BAND_ROWS: usize = 8;
const FRACTION: i64 = 256;
const HALF: i64 = FRACTION / 2;
/// Triangles one parallel job prepares.
const PIECE: u64 = 4096;
/// The guard band, in half screens.
const GUARD: f64 = 8.0;
/// Corners are kept inside this many fixed-point units.
const LIMIT: f64 = (1 << 28) as f64;
const NO_ID: u32 = u32::MAX;

pub(super) struct Context<'a> {
    pub scene: &'a Scene,
    pub view_proj: [f64; 16],
    pub width: i32,
    pub height: i32,
}

impl Context<'_> {
    /// The clip coordinates of a position.
    pub(super) fn clip(&self, p: [f32; 3]) -> [f64; 4] {
        clip_of(&self.view_proj, p)
    }
}

pub(super) fn clip_of(m: &[f64; 16], p: [f32; 3]) -> [f64; 4] {
    let (x, y, z) = (f64::from(p[0]), f64::from(p[1]), f64::from(p[2]));
    std::array::from_fn(|r| m[r] * x + m[4 + r] * y + m[8 + r] * z + m[12 + r])
}

/// The runs of a draw order as one numbered sequence of triangles.
pub(super) struct Seq {
    runs: Vec<Run>,
    /// `ends[i]`: the number of triangles of runs `0..=i`.
    ends: Vec<u64>,
}

impl Seq {
    pub(super) fn new<'a>(runs: impl Iterator<Item = &'a Run>) -> Self {
        let runs: Vec<Run> = runs.copied().collect();
        let mut total = 0u64;
        let ends = runs
            .iter()
            .map(|r| {
                total += u64::from(r.index_count / 3);
                total
            })
            .collect();
        Self { runs, ends }
    }

    /// Triangles in the sequence; capped so that a number fits an id.
    pub(super) fn total(&self) -> u64 {
        self.ends
            .last()
            .copied()
            .unwrap_or(0)
            .min(u64::from(NO_ID) - 1)
    }

    /// The material slot and the first index of triangle `number`.
    pub(super) fn locate(&self, number: u32) -> (u32, usize) {
        let number = u64::from(number);
        let r = self.ends.partition_point(|&end| end <= number);
        let start = if r == 0 { 0 } else { self.ends[r - 1] };
        let run = self.runs[r.min(self.runs.len() - 1)];
        (
            run.slot,
            run.first_index as usize + (number - start) as usize * 3,
        )
    }
}

/// A triangle ready to be walked: snapped corners (fixed point, 8 fractional bits, positive area),
/// their depth and the box of the samples whose centres it can cover.
#[derive(Clone, Copy)]
pub(super) struct Rec {
    x: [i32; 3],
    y: [i32; 3],
    z: [f32; 3],
    bx: [i32; 2],
    by: [i32; 2],
    number: u32,
    first_index: u32,
    slot: u32,
}

/// The prepared triangles of a batch and, apart (so a band scans them fast), their row ranges.
#[derive(Default)]
pub(super) struct Batch {
    pieces: Vec<(Vec<Rec>, Vec<[i32; 2]>)>,
}

impl Batch {
    pub(super) fn is_empty(&self) -> bool {
        self.pieces.iter().all(|(recs, _)| recs.is_empty())
    }

    fn overlapping(&self, y0: i32, y1: i32) -> impl Iterator<Item = &Rec> {
        self.pieces.iter().flat_map(move |(recs, rows)| {
            rows.iter()
                .zip(recs)
                .filter(move |(r, _)| r[1] >= y0 && r[0] < y1)
                .map(|(_, rec)| rec)
        })
    }
}

/// Projects, clips and snaps the triangles `first..last` of `seq`.
pub(super) fn prepare(ctx: &Context, seq: &Seq, first: u64, last: u64) -> Batch {
    let starts: Vec<u64> = (first..last).step_by(PIECE as usize).collect();
    let pieces = starts
        .par_iter()
        .map(|&s| {
            let mut recs = Vec::new();
            let mut rows = Vec::new();
            prepare_piece(ctx, seq, s, (s + PIECE).min(last), &mut recs, &mut rows);
            (recs, rows)
        })
        .collect();
    Batch { pieces }
}

fn prepare_piece(
    ctx: &Context,
    seq: &Seq,
    from: u64,
    to: u64,
    recs: &mut Vec<Rec>,
    rows: &mut Vec<[i32; 2]>,
) {
    let scene = ctx.scene;
    let vertices = &scene.vertices;
    let mut run = seq.ends.partition_point(|&end| end <= from);
    let mut at = from;
    while at < to && run < seq.runs.len() {
        let start = if run == 0 { 0 } else { seq.ends[run - 1] };
        let stop = to.min(seq.ends[run]);
        let r = seq.runs[run];
        for number in at..stop {
            let first = r.first_index as usize + (number - start) as usize * 3;
            let Some(tri) = scene.indices.get(first..first + 3) else {
                continue;
            };
            let (Some(a), Some(b), Some(c)) = (
                vertices.get(tri[0] as usize),
                vertices.get(tri[1] as usize),
                vertices.get(tri[2] as usize),
            ) else {
                continue;
            };
            let clip = [
                ctx.clip(a.position),
                ctx.clip(b.position),
                ctx.clip(c.position),
            ];
            let meta = (number as u32, first as u32, r.slot);
            emit(ctx, clip, meta, recs, rows);
        }
        at = stop;
        run += 1;
    }
}

/// Clip planes as signed distances (inside when not negative): near, `w` above zero, the four sides
/// of the guard band.
fn distances(v: &[f64; 4]) -> [f64; 6] {
    let [x, y, z, w] = *v;
    [
        z + w,
        w - 1e-12,
        GUARD * w - x,
        GUARD * w + x,
        GUARD * w - y,
        GUARD * w + y,
    ]
}

fn emit(
    ctx: &Context,
    clip: [[f64; 4]; 3],
    meta: (u32, u32, u32),
    recs: &mut Vec<Rec>,
    rows: &mut Vec<[i32; 2]>,
) {
    if clip.iter().flatten().any(|c| !c.is_finite()) {
        return;
    }
    let d = clip.map(|v| distances(&v));
    let inside = d.iter().all(|row| row.iter().all(|&x| x >= 0.0));
    if inside {
        push(ctx, [clip[0], clip[1], clip[2]], meta, recs, rows);
        return;
    }
    // Everything beyond one plane: nothing to draw.
    if (0..6).any(|p| d.iter().all(|row| row[p] < 0.0)) {
        return;
    }
    let mut poly: Vec<[f64; 4]> = clip.to_vec();
    for plane in 0..6 {
        poly = clip_polygon(&poly, plane);
        if poly.len() < 3 {
            return;
        }
    }
    for i in 1..poly.len() - 1 {
        push(ctx, [poly[0], poly[i], poly[i + 1]], meta, recs, rows);
    }
}

fn clip_polygon(poly: &[[f64; 4]], plane: usize) -> Vec<[f64; 4]> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    for (i, cur) in poly.iter().enumerate() {
        let next = &poly[(i + 1) % poly.len()];
        let (dc, dn) = (distances(cur)[plane], distances(next)[plane]);
        if dc >= 0.0 {
            out.push(*cur);
        }
        if (dc >= 0.0) != (dn >= 0.0) {
            let t = dc / (dc - dn);
            out.push(std::array::from_fn(|k| cur[k] + (next[k] - cur[k]) * t));
        }
    }
    out
}

/// Snaps one clipped triangle and keeps it when it can cover a sample centre.
fn push(
    ctx: &Context,
    tri: [[f64; 4]; 3],
    (number, first_index, slot): (u32, u32, u32),
    recs: &mut Vec<Rec>,
    rows: &mut Vec<[i32; 2]>,
) {
    let (w, h) = (f64::from(ctx.width), f64::from(ctx.height));
    let mut x = [0i32; 3];
    let mut y = [0i32; 3];
    let mut z = [0f32; 3];
    for (k, v) in tri.iter().enumerate() {
        // Written so that a NaN fails it too.
        if v[3].is_nan() || v[3] <= 0.0 {
            return;
        }
        let inv = 1.0 / v[3];
        let sx = ((v[0] * inv * 0.5 + 0.5) * w * FRACTION as f64).round();
        let sy = ((0.5 - v[1] * inv * 0.5) * h * FRACTION as f64).round();
        if !(sx.is_finite() && sy.is_finite()) {
            return;
        }
        x[k] = sx.clamp(-LIMIT, LIMIT) as i32;
        y[k] = sy.clamp(-LIMIT, LIMIT) as i32;
        z[k] = (v[2] * inv) as f32;
    }
    let (x1, y1) = (i64::from(x[1] - x[0]), i64::from(y[1] - y[0]));
    let (x2, y2) = (i64::from(x[2] - x[0]), i64::from(y[2] - y[0]));
    let area = x1 * y2 - x2 * y1;
    if area == 0 {
        return;
    }
    if area < 0 {
        x.swap(1, 2);
        y.swap(1, 2);
        z.swap(1, 2);
    }
    let range = |c: [i32; 3], limit: i32| {
        let lo = *c.iter().min().unwrap_or(&0);
        let hi = *c.iter().max().unwrap_or(&0);
        // The samples whose centre `s * 256 + 128` lies between the extremes.
        let first = ceil_div(i64::from(lo) - HALF, FRACTION).max(0);
        let last = (i64::from(hi) - HALF)
            .div_euclid(FRACTION)
            .min(i64::from(limit) - 1);
        [first as i32, last as i32]
    };
    let bx = range(x, ctx.width);
    let by = range(y, ctx.height);
    if bx[0] > bx[1] || by[0] > by[1] {
        return;
    }
    recs.push(Rec {
        x,
        y,
        z,
        bx,
        by,
        number,
        first_index,
        slot,
    });
    rows.push(by);
}

fn ceil_div(a: i64, b: i64) -> i64 {
    -(-a).div_euclid(b)
}

/// Walks the samples of `rec` inside rows `y0..y1`, calling `hit(x, y, z)` for each one covered
/// and in front of the far plane, left to right, top to bottom. `budget` counts the rows and
/// samples touched and the walk stops when it is spent.
fn scan(rec: &Rec, y0: i32, y1: i32, budget: &mut i64, mut hit: impl FnMut(i32, i32, f32)) {
    let v = |k: usize| (i64::from(rec.x[k]), i64::from(rec.y[k]));
    let (a0, a1, a2) = (v(0), v(1), v(2));
    let edges = [(a0, a1), (a1, a2), (a2, a0)];
    // Per edge: the cost of a step in x (`slope`), the value at sample 0 of row `y` and the fill rule.
    let slope: [i64; 3] = edges.map(|((_, ay), (_, by))| -(by - ay) * FRACTION);
    let bias: [i64; 3] = edges.map(|((ax, ay), (bx, by))| {
        let (dx, dy) = (bx - ax, by - ay);
        if dy < 0 || (dy == 0 && dx > 0) { 0 } else { -1 }
    });
    let area = ((a1.0 - a0.0) * (a2.1 - a0.1) - (a2.0 - a0.0) * (a1.1 - a0.1)) as f64;
    // The edge `i -> i + 1` is the weight of the corner opposite it.
    let z: [f64; 3] = std::array::from_fn(|i| f64::from(rec.z[(i + 2) % 3]));
    let dzdx = (0..3).map(|i| slope[i] as f64 * z[i]).sum::<f64>() / area;
    let top = rec.by[0].max(y0);
    let bottom = rec.by[1].min(y1 - 1);
    for y in top..=bottom {
        *budget -= 4;
        if *budget <= 0 {
            return;
        }
        let py = i64::from(y) * FRACTION + HALF;
        let base: [i64; 3] = std::array::from_fn(|i| {
            let ((ax, ay), (bx, by)) = edges[i];
            (bx - ax) * (py - ay) - (by - ay) * (HALF - ax)
        });
        let (mut lo, mut hi) = (i64::from(rec.bx[0]), i64::from(rec.bx[1]));
        let mut empty = false;
        for i in 0..3 {
            let c = base[i] + bias[i];
            let s = slope[i];
            if s > 0 {
                lo = lo.max(-c.div_euclid(s));
            } else if s < 0 {
                hi = hi.min(c.div_euclid(-s));
            } else if c < 0 {
                empty = true;
            }
        }
        if empty || lo > hi {
            continue;
        }
        let at = |x: i64| -> f64 {
            (0..3)
                .map(|i| (base[i] + slope[i] * x) as f64 * z[i])
                .sum::<f64>()
                / area
        };
        let z_start = at(lo);
        for x in lo..=hi {
            *budget -= 1;
            let depth = (z_start + dzdx * (x - lo) as f64) as f32;
            if (-1.0001..=1.0).contains(&depth) {
                hit(x as i32, y, depth);
            }
        }
        if *budget <= 0 {
            return;
        }
    }
}

/// A strip of sample rows with its own buffers.
pub(super) struct Band {
    pub(super) y0: i32,
    pub(super) rows: i32,
    pub(super) width: usize,
    pub(super) depth: Vec<f32>,
    id: Vec<u32>,
    /// Encoded colour, 0..255 per channel, kept as floats so blending does not round.
    pub(super) color: Vec<[f32; 3]>,
    budget: i64,
}

impl Band {
    pub(super) fn new(y0: i32, rows: i32, width: usize, overdraw: i64) -> Self {
        let samples = width * rows as usize;
        Self {
            y0,
            rows,
            width,
            depth: vec![f32::INFINITY; samples],
            id: vec![NO_ID; samples],
            color: Vec::new(),
            budget: overdraw * samples as i64,
        }
    }

    pub(super) fn reset_budget(&mut self, overdraw: i64) {
        self.budget = overdraw * (self.width * self.rows as usize) as i64;
    }

    /// Opaque and masked triangles: depth test, depth write, the id of the winner.
    pub(super) fn draw_opaque(&mut self, shader: &Shader, batch: &Batch) {
        let (y0, y1, width) = (self.y0, self.y0 + self.rows, self.width);
        let (depth, id) = (&mut self.depth, &mut self.id);
        for rec in batch.overlapping(y0, y1) {
            if self.budget <= 0 {
                return;
            }
            let cutoff = shader.cutoff(rec.slot);
            scan(rec, y0, y1, &mut self.budget, |x, y, z| {
                let i = (y - y0) as usize * width + x as usize;
                if z >= depth[i] {
                    return;
                }
                if let Some(cutoff) = cutoff
                    && shader.alpha(rec.slot, rec.first_index as usize, x, y) < cutoff
                {
                    return;
                }
                depth[i] = z;
                id[i] = rec.number;
            });
        }
    }

    /// Colours every sample: the background where nothing was drawn, else the shaded winner.
    pub(super) fn shade(&mut self, shader: &Shader, seq: &Seq, background: [u8; 3]) {
        let bg = background.map(f32::from);
        let mut color = Vec::with_capacity(self.id.len());
        for (i, &id) in self.id.iter().enumerate() {
            if id == NO_ID {
                color.push(bg);
                continue;
            }
            let (slot, first) = seq.locate(id);
            let x = (i % self.width) as i32;
            let y = self.y0 + (i / self.width) as i32;
            color.push(
                shader
                    .shade(slot, first, x, y)
                    .map_or(bg, |s| s.rgb.map(f32::from)),
            );
        }
        self.color = color;
    }

    /// Blended triangles, in the order they come: tested against the opaque depth, no depth write,
    /// mixed over what is there.
    pub(super) fn draw_blended(&mut self, shader: &Shader, batch: &Batch) {
        let (y0, y1, width) = (self.y0, self.y0 + self.rows, self.width);
        let (depth, color) = (&self.depth, &mut self.color);
        for rec in batch.overlapping(y0, y1) {
            if self.budget <= 0 {
                return;
            }
            scan(rec, y0, y1, &mut self.budget, |x, y, z| {
                let i = (y - y0) as usize * width + x as usize;
                if z >= depth[i] {
                    return;
                }
                if let Some(s) = shader.shade(rec.slot, rec.first_index as usize, x, y) {
                    let a = s.alpha.clamp(0.0, 1.0);
                    for (c, n) in color[i].iter_mut().zip(s.rgb) {
                        *c = f32::from(n) * a + *c * (1.0 - a);
                    }
                }
            });
        }
    }

    /// Averages the samples of each picture pixel into `out` (`rows / 2` rows of `pixels` pixels).
    pub(super) fn resolve(&self, out: &mut [u8], pixels: usize) {
        let n = super::SUPERSAMPLE;
        for (row, line) in out.chunks_mut(pixels * 3).enumerate() {
            for (px, dst) in line.chunks_mut(3).enumerate() {
                let mut sum = [0f32; 3];
                for dy in 0..n {
                    for dx in 0..n {
                        let at = (row * n + dy) * self.width + px * n + dx;
                        if let Some(c) = self.color.get(at) {
                            for k in 0..3 {
                                sum[k] += c[k];
                            }
                        }
                    }
                }
                for k in 0..3 {
                    dst[k] = (sum[k] / (n * n) as f32 + 0.5).clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}
