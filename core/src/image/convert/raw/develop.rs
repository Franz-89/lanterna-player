//! The development of the sensor data of a camera file, and the tones that make it look like the
//! picture the camera made.
//!
//! What the sensor saw is flat and darker than a camera's picture. With the picture the camera
//! embedded as a reference, each channel gets a curve that matches its histogram to the reference's
//! (so the swap of the first picture for the developed one shows no jump). Without one, the
//! exposure is set from the highlights and a gentle S curve is added.

use std::io::Cursor;

use rawler::decoders::RawDecodeParams;
use rawler::imgop::develop::{ProcessingStep, RawDevelop};

use super::{Camera, color, rawler_error};
use crate::error::{CoreError, Result};

/// Longest side of the reduced pictures the tones are measured on, before their fields of view are
/// made equal.
const MID_SIDE: usize = 512;
/// Longest side of the two pictures that are compared.
const SAMPLE_SIDE: usize = 160;
/// Bins the sorted pairs are averaged in, along the developed values.
const BINS: usize = 64;
/// Fewest pairs a bin needs to count.
const MIN_BIN_PAIRS: usize = 4;
/// Steepest slope of a curve: more would make noise and banding show.
const MAX_SLOPE: f64 = 4.0;
/// A reference value this close to black or white is clipped: it says nothing about the tones.
const CLIP_MARGIN: f32 = 0.5 / 255.0;
/// Pixels at or under this value are black, for the bars around a picture.
const BLACK_BAR: f32 = 0.04;
/// A reference with a spread of tones smaller than this (between its 1st and 99th percentile) is
/// not matched to.
const MIN_SPREAD: f32 = 0.03;
/// Values of a 16 bit channel.
const LEVELS: usize = 65_536;
/// Where the highlights of a picture without a reference land, in display values.
const HIGHLIGHT: f64 = 0.95;
/// How much of the S curve is blended in, without a reference.
const S_CURVE: f64 = 0.35;
/// Most the exposure changes, as a gain on linear light.
const GAIN_RANGE: (f64, f64) = (0.25, 8.0);

/// The picture the camera made, reduced and turned upright, to match the tones to.
pub(super) struct Reference {
    small: Small,
}

impl Reference {
    /// Decodes `jpeg`, whose pixels are to be turned by EXIF `orientation` to be upright.
    pub(super) fn new(jpeg: &[u8], orientation: u8) -> Result<Self> {
        let rgb = image::ImageReader::with_format(Cursor::new(jpeg), image::ImageFormat::Jpeg)
            .decode()
            .map_err(|e| CoreError::Io(e.to_string()))?
            .into_rgb8();
        let (width, height) = (rgb.width() as usize, rgb.height() as usize);
        let raw = rgb.as_raw();
        let small = shrunk(width, height, MID_SIDE, |i| {
            [0, 1, 2].map(|c| f32::from(raw[i * 3 + c]) / 255.0)
        });
        Ok(Self {
            small: small.turned(orientation).without_black_bars(),
        })
    }
}

/// A developed picture, 8 bit, in the orientation of the sensor.
pub(super) struct Rendered {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) rgb: Vec<u8>,
}

/// Develops `camera` and tones it to `reference` (turned upright by `orientation`, as the picture
/// that is developed is) or, without one, by its own highlights.
pub(super) fn render(
    camera: &Camera,
    orientation: u8,
    reference: Option<&Reference>,
) -> Result<Rendered> {
    let raw = camera
        .decoder
        .raw_image(&camera.source, &RawDecodeParams::default(), false)
        .map_err(rawler_error)?;
    // Everything but the colours (see `color`).
    let developed = RawDevelop::new_with(&[
        ProcessingStep::Rescale,
        ProcessingStep::Demosaic,
        ProcessingStep::FujiRotate,
        ProcessingStep::CropActiveArea,
        ProcessingStep::CropDefault,
    ])
    .develop_intermediate(&raw)
    .map_err(rawler_error)?;
    let (width, height) = (developed.dim().w, developed.dim().h);
    let pixels = color::to_srgb(&raw, &developed)?;
    drop((raw, developed));

    let curves = reference
        .and_then(|r| matched_curves(&pixels, width, height, orientation, r))
        .unwrap_or_else(|| {
            let curve = exposure_curve(&pixels);
            [curve.clone(), curve.clone(), curve]
        });
    let to_8_bit = curves.map(|curve| {
        curve
            .iter()
            .map(|&v| ((u32::from(v) * 255 + 32_767) / 65_535) as u8)
            .collect::<Vec<u8>>()
    });
    let eight = |channel: usize, v: u16| to_8_bit[channel][usize::from(v)];
    let mut rgb = Vec::with_capacity(pixels.len());
    rgb.extend(
        pixels
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|px| [eight(0, px[0]), eight(1, px[1]), eight(2, px[2])]),
    );
    Ok(Rendered {
        width: width as u32,
        height: height as u32,
        rgb,
    })
}

/// A picture reduced to a few thousand pixels: three `0..=1` values for each.
#[derive(Debug, Clone, PartialEq)]
struct Small {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 3]>,
}

/// `width` x `height` pixels read by `at` (an index into them) averaged down to `max_side` on the
/// long side (a smaller picture is kept as it is).
fn shrunk(width: usize, height: usize, max_side: usize, at: impl Fn(usize) -> [f32; 3]) -> Small {
    let long = width.max(height).max(1);
    let (out_w, out_h) = if long <= max_side {
        (width, height)
    } else {
        let scale = max_side as f64 / long as f64;
        (
            ((width as f64 * scale).round() as usize).max(1),
            ((height as f64 * scale).round() as usize).max(1),
        )
    };
    let mut pixels = Vec::with_capacity(out_w * out_h);
    for y in 0..out_h {
        let (y0, y1) = span(y, out_h, height);
        for x in 0..out_w {
            let (x0, x1) = span(x, out_w, width);
            let mut sum = [0f32; 3];
            for row in y0..y1 {
                for col in x0..x1 {
                    let px = at(row * width + col);
                    sum[0] += px[0];
                    sum[1] += px[1];
                    sum[2] += px[2];
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as f32;
            pixels.push(sum.map(|v| v / n));
        }
    }
    Small {
        width: out_w,
        height: out_h,
        pixels,
    }
}

/// The source pixels `[from, to)` along a side of `source` pixels that one of `count` output
/// pixels covers.
fn span(index: usize, count: usize, source: usize) -> (usize, usize) {
    let from = index * source / count;
    let to = ((index + 1) * source / count).max(from + 1).min(source);
    (from.min(source - 1), to)
}

impl Small {
    /// The picture turned upright by EXIF `orientation` (`1..=8`; other values leave it).
    fn turned(&self, orientation: u8) -> Small {
        let (w, h) = (self.width, self.height);
        let swapped = (5..=8).contains(&orientation);
        let (out_w, out_h) = if swapped { (h, w) } else { (w, h) };
        let mut pixels = Vec::with_capacity(w * h);
        for y in 0..out_h {
            for x in 0..out_w {
                let (sx, sy) = match orientation {
                    2 => (w - 1 - x, y),
                    3 => (w - 1 - x, h - 1 - y),
                    4 => (x, h - 1 - y),
                    5 => (y, x),
                    6 => (y, h - 1 - x),
                    7 => (w - 1 - y, h - 1 - x),
                    8 => (w - 1 - y, x),
                    _ => (x, y),
                };
                pixels.push(self.pixels[sy * w + sx]);
            }
        }
        Small {
            width: out_w,
            height: out_h,
            pixels,
        }
    }

    /// The picture without the black bars a camera puts around a picture of another shape: the
    /// outer rows and columns that hold nothing but black. A picture that is mostly black is kept.
    fn without_black_bars(&self) -> Small {
        let dark = |px: &[f32; 3]| px.iter().all(|&v| v <= BLACK_BAR);
        let row_dark = |y: usize| {
            self.pixels[y * self.width..(y + 1) * self.width]
                .iter()
                .all(dark)
        };
        let column_dark =
            |x: usize| (0..self.height).all(|y| dark(&self.pixels[y * self.width + x]));
        let top = (0..self.height).take_while(|&y| row_dark(y)).count();
        let bottom = (0..self.height - top)
            .take_while(|&i| row_dark(self.height - 1 - i))
            .count();
        let left = (0..self.width).take_while(|&x| column_dark(x)).count();
        let right = (0..self.width - left)
            .take_while(|&i| column_dark(self.width - 1 - i))
            .count();
        let (kept_w, kept_h) = (self.width - left - right, self.height - top - bottom);
        if kept_w * kept_h * 2 < self.width * self.height {
            return self.clone();
        }
        let mut pixels = Vec::with_capacity(kept_w * kept_h);
        for y in top..top + kept_h {
            pixels.extend_from_slice(
                &self.pixels[y * self.width + left..y * self.width + left + kept_w],
            );
        }
        Small {
            width: kept_w,
            height: kept_h,
            pixels,
        }
    }

    /// The middle of the picture that has the shape `aspect` (width over height).
    fn cropped_to(&self, aspect: f64) -> Small {
        let (w, h) = (self.width, self.height);
        let (crop_w, crop_h) = if w as f64 / h as f64 > aspect {
            (((h as f64 * aspect).round() as usize).clamp(1, w), h)
        } else {
            (w, ((w as f64 / aspect).round() as usize).clamp(1, h))
        };
        let (left, top) = ((w - crop_w) / 2, (h - crop_h) / 2);
        let mut pixels = Vec::with_capacity(crop_w * crop_h);
        for y in top..top + crop_h {
            pixels.extend_from_slice(&self.pixels[y * w + left..y * w + left + crop_w]);
        }
        Small {
            width: crop_w,
            height: crop_h,
            pixels,
        }
    }

    /// The picture averaged (or repeated) to `width` x `height`.
    fn resized(&self, width: usize, height: usize) -> Small {
        let mut pixels = Vec::with_capacity(width * height);
        for y in 0..height {
            let (y0, y1) = span(y, height, self.height);
            for x in 0..width {
                let (x0, x1) = span(x, width, self.width);
                let mut sum = [0f32; 3];
                for row in y0..y1 {
                    for px in &self.pixels[row * self.width + x0..row * self.width + x1] {
                        sum = [sum[0] + px[0], sum[1] + px[1], sum[2] + px[2]];
                    }
                }
                let n = ((y1 - y0) * (x1 - x0)) as f32;
                pixels.push(sum.map(|v| v / n));
            }
        }
        Small {
            width,
            height,
            pixels,
        }
    }

    fn channel(&self, c: usize) -> Vec<f32> {
        self.pixels.iter().map(|px| px[c]).collect()
    }
}

/// One curve for each channel that maps the developed `pixels` (16 bit RGB, `width` x `height`,
/// turned upright by `orientation`) to the tones of `reference`, over the field of view they share.
/// `None` when the reference has too few tones to match to.
fn matched_curves(
    pixels: &[u16],
    width: usize,
    height: usize,
    orientation: u8,
    reference: &Reference,
) -> Option<[Vec<u16>; 3]> {
    let reference = &reference.small;
    let developed = shrunk(width, height, MID_SIDE, |i| {
        [0, 1, 2].map(|c| f32::from(pixels[i * 3 + c]) / 65_535.0)
    })
    .turned(orientation)
    .cropped_to(reference.width as f64 / reference.height as f64);
    let long = reference.width.max(reference.height);
    let scale = SAMPLE_SIDE.min(long) as f64 / long as f64;
    let size = (
        ((reference.width as f64 * scale).round() as usize).max(1),
        ((reference.height as f64 * scale).round() as usize).max(1),
    );
    let developed = developed.resized(size.0, size.1);
    let reference = reference.resized(size.0, size.1);
    let luma: Vec<f32> = reference
        .pixels
        .iter()
        .map(|px| 0.2126 * px[0] + 0.7152 * px[1] + 0.0722 * px[2])
        .collect();
    let (low, high) = percentiles(&luma, 0.01, 0.99);
    if high - low < MIN_SPREAD {
        return None;
    }
    Some([0, 1, 2].map(|c| fit_curve(&developed.channel(c), &reference.channel(c))))
}

/// The values at fractions `a` and `b` of the sorted `values`.
fn percentiles(values: &[f32], a: f32, b: f32) -> (f32, f32) {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    let at = |q: f32| sorted[((sorted.len() - 1) as f32 * q).round() as usize];
    (at(a), at(b))
}

#[derive(Debug, Clone, Copy)]
struct Knot {
    x: f64,
    y: f64,
    weight: f64,
}

/// The 16 bit lookup table that takes the values `developed` to the values `reference` has at the
/// same ranks (histogram matching): the sorted pairs are averaged in bins along the developed
/// values, made non-decreasing and smooth, and their slope is limited. Pairs where the reference
/// is clipped are left out, and the ends are tied to black and white.
fn fit_curve(developed: &[f32], reference: &[f32]) -> Vec<u16> {
    let mut developed = developed.to_vec();
    let mut reference = reference.to_vec();
    developed.sort_by(f32::total_cmp);
    reference.sort_by(f32::total_cmp);

    let mut bins = [(0f64, 0f64, 0usize); BINS];
    for (&x, &y) in developed.iter().zip(&reference) {
        if y <= CLIP_MARGIN || y >= 1.0 - CLIP_MARGIN {
            continue;
        }
        let bin = ((x * BINS as f32) as usize).min(BINS - 1);
        bins[bin].0 += f64::from(x);
        bins[bin].1 += f64::from(y);
        bins[bin].2 += 1;
    }
    let mut knots: Vec<Knot> = bins
        .iter()
        .filter(|b| b.2 >= MIN_BIN_PAIRS)
        .map(|&(x, y, n)| Knot {
            x: x / n as f64,
            y: y / n as f64,
            weight: n as f64,
        })
        .collect();
    if knots.is_empty() {
        return (0..LEVELS).map(|v| v as u16).collect();
    }
    non_decreasing(&mut knots);
    smooth(&mut knots);

    let mut curve: Vec<(f64, f64)> = knots.iter().map(|k| (k.x, k.y)).collect();
    if curve[0].0 > 1e-9 {
        curve.insert(0, (0.0, 0.0));
    }
    if curve[curve.len() - 1].0 < 1.0 - 1e-9 {
        curve.push((1.0, 1.0));
    }
    limit_slope(&mut curve);
    lookup(&curve)
}

/// Pools neighbours that fall (weighted by their pairs) until none does.
fn non_decreasing(knots: &mut [Knot]) {
    let mut blocks: Vec<(f64, f64, usize)> = Vec::new();
    for knot in knots.iter() {
        blocks.push((knot.y, knot.weight, 1));
        while let [.., a, b] = blocks[..]
            && a.0 > b.0
        {
            blocks.truncate(blocks.len() - 2);
            let weight = a.1 + b.1;
            blocks.push(((a.0 * a.1 + b.0 * b.1) / weight, weight, a.2 + b.2));
        }
    }
    let mut at = 0;
    for (y, _, count) in blocks {
        for knot in &mut knots[at..at + count] {
            knot.y = y;
        }
        at += count;
    }
}

/// A 1-2-1 average along the knots (it keeps them non-decreasing).
fn smooth(knots: &mut [Knot]) {
    let ys: Vec<f64> = knots.iter().map(|k| k.y).collect();
    let last = ys.len() - 1;
    for (i, knot) in knots.iter_mut().enumerate() {
        knot.y = (ys[i.saturating_sub(1)] + 2.0 * ys[i] + ys[(i + 1).min(last)]) / 4.0;
    }
}

/// Caps the slope of the curve (from its first point, then from its last one, which stays where it
/// is) and keeps it non-decreasing.
fn limit_slope(curve: &mut [(f64, f64)]) {
    for i in 1..curve.len() {
        let dx = curve[i].0 - curve[i - 1].0;
        curve[i].1 = curve[i]
            .1
            .min(curve[i - 1].1 + MAX_SLOPE * dx)
            .max(curve[i - 1].1);
    }
    let last = curve.len() - 1;
    curve[last].1 = curve[last].1.max(curve[last - 1].1).min(1.0);
    for i in (0..last).rev() {
        let dx = curve[i + 1].0 - curve[i].0;
        curve[i].1 = curve[i]
            .1
            .max(curve[i + 1].1 - MAX_SLOPE * dx)
            .min(curve[i + 1].1);
    }
}

/// The 16 bit table of the piecewise linear `curve` (points with rising `x` over `0..=1`).
fn lookup(curve: &[(f64, f64)]) -> Vec<u16> {
    let mut table = Vec::with_capacity(LEVELS);
    let mut segment = 0;
    for v in 0..LEVELS {
        let x = v as f64 / (LEVELS - 1) as f64;
        while segment + 2 < curve.len() && x > curve[segment + 1].0 {
            segment += 1;
        }
        let ((x0, y0), (x1, y1)) = (curve[segment], curve[segment + 1]);
        let t = if x1 > x0 {
            ((x - x0) / (x1 - x0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let y = (y0 + t * (y1 - y0)).clamp(0.0, 1.0);
        table.push((y * 65_535.0).round() as u16);
    }
    table
}

fn to_linear(display: f64) -> f64 {
    if display <= 0.040_45 {
        display / 12.92
    } else {
        ((display + 0.055) / 1.055).powf(2.4)
    }
}

fn to_display(linear: f64) -> f64 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

fn s_curve(x: f64) -> f64 {
    (1.0 - S_CURVE) * x + S_CURVE * x * x * (3.0 - 2.0 * x)
}

/// The table for a picture with no reference: an exposure that takes the 99th percentile of its
/// luminance to [`HIGHLIGHT`] after a gentle S curve.
fn exposure_curve(pixels: &[u16]) -> Vec<u16> {
    const BINS: usize = 4096;
    let mut histogram = vec![0usize; BINS];
    for px in pixels.as_chunks::<3>().0 {
        let luma =
            0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2]);
        histogram[((luma / 65_535.0 * (BINS - 1) as f32) as usize).min(BINS - 1)] += 1;
    }
    let total: usize = histogram.iter().sum();
    let mut seen = 0;
    let mut top = 0;
    for (bin, count) in histogram.iter().enumerate() {
        seen += count;
        top = bin;
        if seen * 100 >= total * 99 {
            break;
        }
    }
    let top = (top + 1) as f64 / BINS as f64;
    // The display value that the S curve takes to HIGHLIGHT.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = (low + high) / 2.0;
        if s_curve(mid) < HIGHLIGHT {
            low = mid;
        } else {
            high = mid;
        }
    }
    let gain = if top < 0.002 {
        1.0
    } else {
        (to_linear(high) / to_linear(top)).clamp(GAIN_RANGE.0, GAIN_RANGE.1)
    };
    (0..LEVELS)
        .map(|v| {
            let lit = (to_linear(v as f64 / (LEVELS - 1) as f64) * gain).min(1.0);
            (s_curve(to_display(lit)).clamp(0.0, 1.0) * 65_535.0).round() as u16
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(table: &[u16], x: f64) -> f64 {
        f64::from(table[(x * 65_535.0).round() as usize]) / 65_535.0
    }

    fn ramp(n: usize, from: f32, to: f32) -> Vec<f32> {
        (0..n)
            .map(|i| from + (to - from) * i as f32 / (n - 1) as f32)
            .collect()
    }

    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut state = seed;
        (0..n)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 8) as f32 / (1u32 << 24) as f32
            })
            .collect()
    }

    #[test]
    fn equal_pictures_give_the_identity() {
        let values = ramp(6000, 0.0, 1.0);
        let table = fit_curve(&values, &values);
        assert_eq!(table.len(), LEVELS);
        for x in [0.0, 0.1, 0.25, 0.5, 0.75, 0.9, 1.0] {
            assert!((at(&table, x) - x).abs() < 0.01, "{x}: {}", at(&table, x));
        }
        let noisy = noise(6000, 1);
        let table = fit_curve(&noisy, &noisy);
        for x in [0.1, 0.3, 0.5, 0.7, 0.9] {
            assert!((at(&table, x) - x).abs() < 0.03, "{x}: {}", at(&table, x));
        }
    }

    #[test]
    fn a_known_curve_is_recovered() {
        let developed = noise(20_000, 7);
        let curve = |x: f32| 0.5 - 0.5 * (std::f32::consts::PI * x).cos();
        let reference: Vec<f32> = developed.iter().map(|&x| curve(x)).collect();
        let table = fit_curve(&developed, &reference);
        for x in [0.1, 0.2, 0.35, 0.5, 0.65, 0.8, 0.9] {
            let want = f64::from(curve(x as f32));
            assert!(
                (at(&table, x) - want).abs() < 0.04,
                "{x}: {} vs {want}",
                at(&table, x)
            );
        }
        // A brighter reference lifts the developed values.
        let lifted: Vec<f32> = developed.iter().map(|&x| x.powf(0.6)).collect();
        let table = fit_curve(&developed, &lifted);
        for x in [0.1f64, 0.3, 0.5, 0.7] {
            let want = x.powf(0.6);
            assert!(
                (at(&table, x) - want).abs() < 0.05,
                "{x}: {} vs {want}",
                at(&table, x)
            );
        }
    }

    #[test]
    fn the_curve_never_falls_and_its_slope_is_limited() {
        for seed in 1..6 {
            let developed = noise(5000, seed);
            let reference = noise(5000, seed * 31 + 5);
            let table = fit_curve(&developed, &reference);
            assert!(table.windows(2).all(|w| w[0] <= w[1]), "seed {seed}");
        }
        // A reference that is flat in the middle: the steps around it stay within the slope.
        let developed = ramp(8000, 0.0, 1.0);
        let reference: Vec<f32> = developed
            .iter()
            .map(|&x| {
                if x < 0.5 {
                    x * 0.2
                } else {
                    0.1 + (x - 0.5) * 1.8
                }
            })
            .collect();
        let table = fit_curve(&developed, &reference);
        assert!(table.windows(2).all(|w| w[0] <= w[1]));
        let step = 1.0 / 64.0;
        for i in 0..63 {
            let (a, b) = (
                at(&table, i as f64 * step),
                at(&table, (i + 1) as f64 * step),
            );
            assert!(
                (b - a) / step < MAX_SLOPE + 0.8,
                "{i}: slope {}",
                (b - a) / step
            );
        }
    }

    #[test]
    fn a_clipped_reference_does_not_drag_the_curve_down() {
        let developed = ramp(8000, 0.0, 1.0);
        let reference: Vec<f32> = developed.iter().map(|&x| (x * 1.4).min(1.0)).collect();
        let table = fit_curve(&developed, &reference);
        for x in [0.1, 0.3, 0.5] {
            assert!(
                (at(&table, x) - x * 1.4).abs() < 0.04,
                "{x}: {}",
                at(&table, x)
            );
        }
        assert!(at(&table, 1.0) > 0.99);
        assert!(at(&table, 0.9) > 0.9);
    }

    #[test]
    fn a_flat_reference_is_not_matched_to() {
        let flat = Small {
            width: 4,
            height: 4,
            pixels: vec![[0.5; 3]; 16],
        };
        let reference = Reference { small: flat };
        let pixels = vec![30_000u16; 4 * 4 * 3];
        assert!(matched_curves(&pixels, 4, 4, 1, &reference).is_none());
    }

    #[test]
    fn pictures_with_the_same_view_match_through_any_orientation_and_size() {
        // A developed picture 6 x 4 whose right part is brighter, and the reference: the same picture
        // turned (orientation 6) and 3 times smaller, with other tones.
        let (w, h) = (60usize, 40usize);
        let value = |x: usize, y: usize| {
            0.1 + 0.8 * (x as f32 / (w - 1) as f32) * (0.5 + 0.5 * y as f32 / (h - 1) as f32)
        };
        let mut pixels = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let v = (value(x, y) * 65_535.0) as u16;
                pixels.extend_from_slice(&[v, v, v]);
            }
        }
        let upright = Small {
            width: w / 3,
            height: h / 3,
            pixels: (0..(h / 3))
                .flat_map(|y| (0..(w / 3)).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let v = value(x * 3 + 1, y * 3 + 1).powf(0.7);
                    [v; 3]
                })
                .collect(),
        };
        // Stored sideways: turning it by 6 makes it upright; the developed one is stored upright
        // too when its orientation is 1.
        let reference = Reference { small: upright };
        let curves = matched_curves(&pixels, w, h, 1, &reference).unwrap();
        for x in [0.2f64, 0.4, 0.6, 0.8] {
            let want = x.powf(0.7);
            assert!(
                (at(&curves[1], x) - want).abs() < 0.06,
                "{x}: {} vs {want}",
                at(&curves[1], x)
            );
        }
    }

    #[test]
    fn turning_a_picture_follows_exif_orientation() {
        // 3 x 2:  a b c / d e f
        let small = Small {
            width: 3,
            height: 2,
            pixels: (0..6).map(|i| [i as f32; 3]).collect(),
        };
        let order =
            |o: u8| -> Vec<u8> { small.turned(o).pixels.iter().map(|p| p[0] as u8).collect() };
        assert_eq!(order(1), [0, 1, 2, 3, 4, 5]);
        assert_eq!(order(2), [2, 1, 0, 5, 4, 3]);
        assert_eq!(order(3), [5, 4, 3, 2, 1, 0]);
        assert_eq!(order(4), [3, 4, 5, 0, 1, 2]);
        assert_eq!(order(5), [0, 3, 1, 4, 2, 5]);
        assert_eq!(order(6), [3, 0, 4, 1, 5, 2]);
        assert_eq!(order(7), [5, 2, 4, 1, 3, 0]);
        assert_eq!(order(8), [2, 5, 1, 4, 0, 3]);
        let turned = small.turned(6);
        assert_eq!((turned.width, turned.height), (2, 3));
        assert_eq!(small.turned(0), small);
    }

    #[test]
    fn black_bars_around_a_picture_are_cut_off() {
        // 6 x 6: a black row on top, one at the bottom, a black column at the left.
        let mut pixels = vec![[0.0; 3]; 36];
        for y in 1..5 {
            for x in 1..6 {
                pixels[y * 6 + x] = [0.5; 3];
            }
        }
        let framed = Small {
            width: 6,
            height: 6,
            pixels,
        };
        let cut = framed.without_black_bars();
        assert_eq!((cut.width, cut.height), (5, 4));
        assert!(cut.pixels.iter().all(|p| p[0] == 0.5));
        // A dark picture is not a bar.
        let dark = Small {
            width: 4,
            height: 4,
            pixels: vec![[0.01; 3]; 16],
        };
        assert_eq!(dark.without_black_bars(), dark);
        let mostly_black = Small {
            width: 2,
            height: 4,
            pixels: [[0.0; 3]; 6].into_iter().chain([[0.9; 3]; 2]).collect(),
        };
        assert_eq!(mostly_black.without_black_bars(), mostly_black);
    }

    #[test]
    fn reducing_cropping_and_resizing_keep_the_means() {
        let small = shrunk(8, 4, 4, |i| [i as f32; 3]);
        assert_eq!((small.width, small.height), (4, 2));
        // The first output pixel averages source pixels 0, 1, 8, 9.
        assert_eq!(small.pixels[0], [4.5; 3]);
        assert_eq!(shrunk(8, 4, 100, |i| [i as f32; 3]).width, 8);
        let cropped = small.cropped_to(1.0);
        assert_eq!((cropped.width, cropped.height), (2, 2));
        assert_eq!(cropped.pixels[0], small.pixels[1]);
        let wide = small.cropped_to(4.0);
        assert_eq!((wide.width, wide.height), (4, 1));
        let big = small.resized(8, 4);
        assert_eq!((big.width, big.height), (8, 4));
        assert_eq!(big.pixels[0], small.pixels[0]);
        assert_eq!(small.resized(2, 1).pixels.len(), 2);
    }

    #[test]
    fn without_a_reference_the_highlights_reach_the_target() {
        // Luma goes from 0 to 0.5 in display values.
        let mut pixels = Vec::new();
        for i in 0..10_000u32 {
            let v = (i as f32 / 10_000.0 * 0.5 * 65_535.0) as u16;
            pixels.extend_from_slice(&[v, v, v]);
        }
        let table = exposure_curve(&pixels);
        assert!(table.windows(2).all(|w| w[0] <= w[1]));
        let top = at(&table, 0.495);
        assert!((top - 0.95).abs() < 0.03, "{top}");
        assert!(at(&table, 0.25) > 0.25);
        // A bright picture is not made brighter, and black stays black.
        let bright = vec![60_000u16; 300];
        assert!(at(&exposure_curve(&bright), 0.9) <= 0.95 + 0.01);
        assert_eq!(table[0], 0);
        let black = vec![0u16; 300];
        assert_eq!(exposure_curve(&black)[0], 0);
    }
}
