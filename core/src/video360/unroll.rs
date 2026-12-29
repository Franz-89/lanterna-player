//! CPU remapping of two side-by-side fisheyes into a level equirectangular sphere.

use std::f64::consts::PI;
use std::sync::OnceLock;

use rayon::prelude::*;

use super::projection::{DualFisheye, FisheyeLens, IDENTITY, Rotation};

#[cfg(test)]
mod tests;

const COORD_BITS: u32 = 10;
const COORD_ONE: i32 = 1 << COORD_BITS;
const BLEND_ONE: i32 = 1 << 12;

pub(crate) struct Unroller {
    source: (u32, u32),
    size: (u32, u32),
    lenses: [Lens; 2],
    // Grid coordinates are in half pixels, so both 4:2:0 and luma centres are integers.
    shift: u32,
    longitude: Vec<(f64, f64)>,
    latitude: Vec<(f64, f64)>,
    grid: Vec<[Point; 2]>,
}

impl Unroller {
    pub(crate) fn new(lenses: DualFisheye, source: (u32, u32)) -> Self {
        let size = Self::size_for(source);
        // About one degree, capped at 16 pixels. Wider lenses stretch more at the rim.
        let wide = lenses.lenses.iter().any(|lens| lens.half_fov > 110.0);
        let step = (size.1 / if wide { 180 } else { 90 }).clamp(1, 32);
        let shift = step.ilog2();
        let step = 1 << shift;
        let longitude = (0..=size.0.saturating_mul(2).div_ceil(step))
            .map(|x| (PI * (f64::from(x * step) / f64::from(size.0) - 1.0)).sin_cos())
            .collect::<Vec<_>>();
        let latitude = (0..=size.1.saturating_mul(2).div_ceil(step))
            .map(|y| (PI * (0.5 - f64::from(y * step) / (2.0 * f64::from(size.1)))).sin_cos())
            .collect::<Vec<_>>();
        let grid = vec![[Point::default(); 2]; longitude.len() * latitude.len()];
        Self {
            source,
            size,
            lenses: lenses.lenses.map(|lens| Lens::new(lens, source)),
            shift,
            longitude,
            latitude,
            grid,
        }
    }

    pub(crate) fn size_for(source: (u32, u32)) -> (u32, u32) {
        let height = (source.1 & !1).max(2);
        (2 * height, height)
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Builds a map for this frame, reusing the grid. The level turns world rays into camera rays.
    pub(crate) fn map(&mut self, level: Option<&Rotation>) -> Map<'_> {
        let level = level.unwrap_or(&IDENTITY);
        let axes = self.lenses.map(|lens| {
            lens.axes
                .map(|row| [0, 1, 2].map(|i| dot(row, [level[0][i], level[1][i], level[2][i]])))
        });
        let width = self.longitude.len();
        let padding = 2.0 * PI * f64::from(1 << self.shift) / f64::from(self.size.0);
        self.grid
            .par_chunks_exact_mut(width)
            .zip(&self.latitude)
            .for_each(|(row, &(sin_lat, cos_lat))| {
                for (points, &(sin_lon, cos_lon)) in row.iter_mut().zip(&self.longitude) {
                    let ray = [sin_lon * cos_lat, sin_lat, cos_lon * cos_lat];
                    for i in 0..2 {
                        points[i] =
                            self.lenses[i].point(axes[i].map(|axis| dot(axis, ray)), padding);
                    }
                }
            });
        Map {
            source: self.source,
            size: self.size,
            shift: self.shift,
            width,
            grid: &self.grid,
        }
    }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[derive(Clone, Copy)]
struct Lens {
    axes: Rotation,
    centre: [f64; 2],
    scale: f64,
    half_fov: f64,
    ramp: f64,
    k: [f64; 5],
}

impl Lens {
    fn new(lens: FisheyeLens, (width, height): (u32, u32)) -> Self {
        let (sy, cy) = lens.yaw.to_radians().sin_cos();
        let (sp, cp) = lens.pitch.to_radians().sin_cos();
        let (sr, cr) = lens.roll.to_radians().sin_cos();
        let half_fov = lens.half_fov.to_radians();
        Self {
            axes: [
                [cr * cy + sr * sp * sy, -sr * cp, -cr * sy + sr * sp * cy],
                [sr * cy - cr * sp * sy, cr * cp, -sr * sy - cr * sp * cy],
                [cp * sy, sp, cp * cy],
            ],
            centre: [lens.u * f64::from(width), lens.v * f64::from(height)],
            scale: lens.radius * f64::from(height) / half_fov,
            half_fov,
            ramp: (2.0 * (lens.half_fov - 90.0)).max(1.0).to_radians(),
            k: lens.k,
        }
    }

    fn point(self, [x, y, z]: [f64; 3], padding: f64) -> Point {
        let length = (x * x + y * y).sqrt();
        let theta = length.atan2(z);
        // A cell touching the rim needs the UV of its outer corners too. The antipode is
        // outside those cells, where extending radial UVs would be singular.
        if theta > self.half_fov + padding || (z < 0.0 && length <= 1e-7) {
            return Point::default();
        }
        let t2 = theta * theta;
        let [k1, k2, k3, k4, k5] = self.k;
        let distorted = theta * (1.0 + t2 * (k1 + t2 * (k2 + t2 * (k3 + t2 * (k4 + t2 * k5)))));
        let r = if length > 1e-7 {
            self.scale * distorted / length
        } else {
            0.0
        };
        let w = ((self.half_fov - theta) / self.ramp).clamp(0.0, 1.0);
        Point([
            ((self.centre[0] + x * r) * f64::from(COORD_ONE)).round() as i32,
            ((self.centre[1] - y * r) * f64::from(COORD_ONE)).round() as i32,
            (w * w * (3.0 - 2.0 * w) * f64::from(BLEND_ONE)).round() as i32,
        ])
    }
}

/// Source edge coordinates in pixels, and the lens's blend weight, all in fixed point.
#[derive(Clone, Copy, Default)]
struct Point([i32; 3]);

/// A horizontal run through a grid cell, after interpolation between its top and bottom.
struct Span {
    value: [i32; 3],
    advance: [i32; 3],
    visible: bool,
}

impl Span {
    fn new(corners: [Point; 4], offset: (i32, i32), shift: u32, spacing: i32) -> Self {
        let [a, b, c, d] = corners.map(|point| point.0);
        let visible = a[2] | b[2] | c[2] | d[2] != 0;
        let mut span = Self {
            value: [0; 3],
            advance: [0; 3],
            visible,
        };
        if visible {
            for i in 0..3 {
                let left = a[i] + (((c[i] - a[i]) * offset.1) >> shift);
                let right = b[i] + (((d[i] - b[i]) * offset.1) >> shift);
                let dx = right - left;
                span.value[i] = (left << shift) + dx * offset.0;
                span.advance[i] = dx * spacing;
            }
        }
        span
    }

    #[inline]
    fn next(&mut self, shift: u32) -> [i32; 3] {
        let point = self.value.map(|v| v >> shift);
        for i in 0..3 {
            self.value[i] += self.advance[i];
        }
        point
    }
}

pub(crate) struct Map<'a> {
    source: (u32, u32),
    size: (u32, u32),
    shift: u32,
    width: usize,
    grid: &'a [[Point; 2]],
}

pub(crate) trait Sample: Copy + Default + Send + Sync {
    fn value(self) -> i32;
    fn from_value(value: i32) -> Self;
}

impl Sample for u8 {
    #[inline]
    fn value(self) -> i32 {
        i32::from(self)
    }

    #[inline]
    fn from_value(value: i32) -> Self {
        value as Self
    }
}

impl Sample for u16 {
    #[inline]
    fn value(self) -> i32 {
        i32::from(self)
    }

    #[inline]
    fn from_value(value: i32) -> Self {
        value as Self
    }
}

impl Map<'_> {
    /// Remaps a plane with row strides in samples. Chroma is 4:2:0, cosited left and centred
    /// vertically, on both sides of the transform. `max` is the largest code value (e.g. 1023).
    pub(crate) fn plane<T: Sample>(
        &self,
        source: &[T],
        output: &mut [T],
        strides: (usize, usize),
        channels: usize,
        chroma: bool,
        max: T,
    ) {
        match (channels, chroma) {
            (1, true) => self.remap::<T, 1, true>(source, output, strides, max.value()),
            (1, false) => self.remap::<T, 1, false>(source, output, strides, max.value()),
            (3, false) => self.remap::<T, 3, false>(source, output, strides, max.value()),
            (4, false) => self.remap::<T, 4, false>(source, output, strides, max.value()),
            _ => panic!("a plane needs one channel for YUV or three or four for RGB(A)"),
        }
    }

    fn remap<T: Sample, const C: usize, const CHROMA: bool>(
        &self,
        source: &[T],
        output: &mut [T],
        (src_stride, dst_stride): (usize, usize),
        max: i32,
    ) {
        let scale = if CHROMA { 2 } else { 1 };
        let (sw, sh) = self.source;
        let split = (sw - 1).div_ceil(2 * scale) as usize;
        let sw = sw.div_ceil(scale) as usize;
        let sh = sh.div_ceil(scale) as usize;
        let (dw, dh) = (
            self.size.0 as usize / scale as usize,
            self.size.1 as usize / scale as usize,
        );
        assert!(src_stride >= sw * C && dst_stride >= dw * C && split > 0 && split < sw);
        assert!(source.len() >= (sh - 1) * src_stride + sw * C);
        assert!(output.len() >= (dh - 1) * dst_stride + dw * C);
        let step = 1 << self.shift;
        let spacing = 2 * scale as usize;
        let taps = cubic_weights();
        let lenses = [(0, split - 1), (split, sw - 1)].map(|(left, right)| Raster {
            source,
            stride: src_stride,
            left,
            right,
            bottom: sh - 1,
            taps,
        });
        // A lens can be turned a quarter turn. Short tiles keep adjacent source taps together
        // in cache even when a horizontal run walks down the source.
        const TILE_ROWS: usize = 8;
        const TILE_COLS: usize = 128;
        output[..(dh - 1) * dst_stride + dw * C]
            .par_chunks_mut(TILE_ROWS * dst_stride)
            .enumerate()
            .for_each(|(tile, rows)| {
                for start in (0..dw).step_by(TILE_COLS) {
                    let end = (start + TILE_COLS).min(dw);
                    for (dy, row) in rows.chunks_mut(dst_stride).enumerate() {
                        let y = tile * TILE_ROWS + dy;
                        let gy = y * spacing + if CHROMA { 2 } else { 1 };
                        let (top, bottom) =
                            self.grid[(gy >> self.shift) * self.width..].split_at(self.width);
                        let oy = (gy & (step - 1)) as i32;
                        let mut x = start;
                        while x < end {
                            let gx = x * spacing + 1;
                            let col = gx >> self.shift;
                            let offset = gx & (step - 1);
                            let count = (step - offset).div_ceil(spacing).min(end - x);
                            let spans = [0, 1].map(|i| {
                                Span::new(
                                    [
                                        top[col][i],
                                        top[col + 1][i],
                                        bottom[col][i],
                                        bottom[col + 1][i],
                                    ],
                                    (offset as i32, oy),
                                    self.shift,
                                    spacing as i32,
                                )
                            });
                            let part = &mut row[x * C..(x + count) * C];
                            match spans {
                                [a, b] if a.visible && b.visible => {
                                    both::<T, C, CHROMA>(part, lenses, a, b, self.shift, max)
                                }
                                [a, _] if a.visible => {
                                    single::<T, C, CHROMA>(part, lenses[0], a, self.shift, max)
                                }
                                [_, b] if b.visible => {
                                    single::<T, C, CHROMA>(part, lenses[1], b, self.shift, max)
                                }
                                _ => part.fill(T::default()),
                            }
                            x += count;
                        }
                    }
                }
            });
    }
}

#[derive(Clone, Copy)]
struct Raster<'a, T> {
    source: &'a [T],
    stride: usize,
    left: usize,
    right: usize,
    bottom: usize,
    taps: &'a [[i32; 4]; 256],
}

fn single<T: Sample, const C: usize, const CHROMA: bool>(
    output: &mut [T],
    lens: Raster<'_, T>,
    mut span: Span,
    shift: u32,
    max: i32,
) {
    for pixel in output.as_chunks_mut::<C>().0 {
        let [x, y, weight] = span.next(shift);
        let samples = if weight == 0 {
            [0; C]
        } else {
            lens.sample::<C, CHROMA>(x, y)
        };
        for (out, sample) in pixel.iter_mut().zip(samples) {
            *out = T::from_value(sample.clamp(0, max));
        }
    }
}

fn both<T: Sample, const C: usize, const CHROMA: bool>(
    output: &mut [T],
    lenses: [Raster<'_, T>; 2],
    mut a: Span,
    mut b: Span,
    shift: u32,
    max: i32,
) {
    for pixel in output.as_chunks_mut::<C>().0 {
        let [ax, ay, aw] = a.next(shift);
        let [bx, by, bw] = b.next(shift);
        let samples = match (aw, bw) {
            (0, 0) => [0; C],
            (_, 0) => lenses[0].sample::<C, CHROMA>(ax, ay),
            (0, _) => lenses[1].sample::<C, CHROMA>(bx, by),
            _ => {
                let a = lenses[0].sample::<C, CHROMA>(ax, ay);
                let b = lenses[1].sample::<C, CHROMA>(bx, by);
                let sum = aw + bw;
                std::array::from_fn(|c| (a[c] * aw + b[c] * bw + sum / 2) / sum)
            }
        };
        for (out, sample) in pixel.iter_mut().zip(samples) {
            *out = T::from_value(sample.clamp(0, max));
        }
    }
}

impl<T: Sample> Raster<'_, T> {
    #[inline]
    fn sample<const C: usize, const CHROMA: bool>(self, x: i32, y: i32) -> [i32; C] {
        let x = x - COORD_ONE / 2;
        if CHROMA {
            self.linear::<C>(x >> 1, (y - COORD_ONE) >> 1)
        } else {
            self.cubic::<C>(x, y - COORD_ONE / 2)
        }
    }

    #[inline]
    fn linear<const C: usize>(self, x: i32, y: i32) -> [i32; C] {
        let (xi, xf) = coordinate(x, self.left, self.right);
        let (yi, yf) = coordinate(y, 0, self.bottom);
        let xj = (xi + 1).min(self.right);
        let yj = (yi + 1).min(self.bottom);
        std::array::from_fn(|c| {
            let ix = xi * C + c;
            let jx = xj * C + c;
            let top = self.source[yi * self.stride + ix].value() * (256 - xf)
                + self.source[yi * self.stride + jx].value() * xf;
            let bottom = self.source[yj * self.stride + ix].value() * (256 - xf)
                + self.source[yj * self.stride + jx].value() * xf;
            // Shift before multiplying to keep the 16-bit path in i32.
            ((top >> 4) * (256 - yf) + (bottom >> 4) * yf + 2048) >> 12
        })
    }

    #[inline]
    fn cubic<const C: usize>(self, x: i32, y: i32) -> [i32; C] {
        let (xi, yi) = (x >> COORD_BITS, y >> COORD_BITS);
        if xi > self.left as i32
            && xi + 2 <= self.right as i32
            && yi > 0
            && yi + 2 <= self.bottom as i32
        {
            let wx = self.taps[fraction(x) as usize];
            let wy = self.taps[fraction(y) as usize];
            let first = (yi as usize - 1) * self.stride + (xi as usize - 1) * C;
            let [a, b, d, e] = [0, 1, 2, 3].map(|row| {
                let at = first + row * self.stride;
                &self.source[at..][..4 * C]
            });
            return std::array::from_fn(|c| {
                let columns = [0, C, 2 * C, 3 * C].map(|i| {
                    let i = i + c;
                    (a[i].value() * wy[0]
                        + b[i].value() * wy[1]
                        + d[i].value() * wy[2]
                        + e[i].value() * wy[3])
                        >> 4
                });
                (columns[0] * wx[0]
                    + columns[1] * wx[1]
                    + columns[2] * wx[2]
                    + columns[3] * wx[3]
                    + 2048)
                    >> 12
            });
        }
        self.cubic_edge::<C>(x, y)
    }

    fn cubic_edge<const C: usize>(self, x: i32, y: i32) -> [i32; C] {
        let (xi, xf) = coordinate(x, self.left, self.right);
        let (yi, yf) = coordinate(y, 0, self.bottom);
        let wx = self.taps[xf as usize];
        let wy = self.taps[yf as usize];
        let rows = [
            yi.saturating_sub(1),
            yi,
            (yi + 1).min(self.bottom),
            (yi + 2).min(self.bottom),
        ];
        let columns = [
            xi.saturating_sub(1).max(self.left),
            xi,
            (xi + 1).min(self.right),
            (xi + 2).min(self.right),
        ];
        let mut accum = [0; C];
        for (row, wy) in rows.into_iter().zip(wy) {
            let row = &self.source[row * self.stride..][..(self.right + 1) * C];
            for (c, out) in accum.iter_mut().enumerate() {
                let [a, b, d, e] = columns.map(|x| row[x * C + c].value());
                *out += ((a * wx[0] + b * wx[1] + d * wx[2] + e * wx[3]) >> 4) * wy;
            }
        }
        accum.map(|sum| (sum + 2048) >> 12)
    }
}

#[inline]
fn coordinate(value: i32, lo: usize, hi: usize) -> (usize, i32) {
    let value = value.clamp((lo as i32) << COORD_BITS, (hi as i32) << COORD_BITS);
    ((value >> COORD_BITS) as usize, fraction(value))
}

#[inline]
fn fraction(value: i32) -> i32 {
    (value >> (COORD_BITS - 8)) & 255
}

fn cubic_weights() -> &'static [[i32; 4]; 256] {
    static WEIGHTS: OnceLock<[[i32; 4]; 256]> = OnceLock::new();
    WEIGHTS.get_or_init(|| {
        std::array::from_fn(|i| {
            let f = i as f64 / 256.0;
            let w0 = (256.0 * f * (-0.5 + f * (1.0 - 0.5 * f))).round() as i32;
            let w1 = (256.0 * (1.0 + f * f * (-2.5 + 1.5 * f))).round() as i32;
            let w3 = (256.0 * f * f * (-0.5 + 0.5 * f)).round() as i32;
            [w0, w1, 256 - w0 - w1 - w3, w3]
        })
    })
}
