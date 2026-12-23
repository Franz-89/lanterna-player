//! The automatic buttons: white balance, white from a picked grey, and Enhance.

use rayon::prelude::*;

use super::adjustments::Adjustments;
use super::analysis::{grid_step, histogram};
use super::colour::ColorSpace;
use super::pixels::PixelBuf;
use super::white;

/// Most temperature and tint the automatic white balance sets.
const AUTO_WHITE_LIMIT: f32 = 0.75;
/// Pixels with a channel at or above this (0 to 1) count as clipped.
const CLIPPED: f32 = 0.98;
/// Pixels with every channel below this count as too dark to tell a colour.
const DARK: f32 = 0.08;
/// Fewest pixels the automatic white balance needs.
const MIN_SAMPLES: u64 = 200;
/// Half the side of the square a picked grey is the mean of.
const PICK_RADIUS: usize = 2;

/// Temperature and tint, as the sliders take them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct White {
    pub temperature: f32,
    pub tint: f32,
}

/// The mean colour in linear light of the pixels `keep` accepts, from the grid.
fn mean_linear(
    picture: &PixelBuf,
    space: &ColorSpace,
    keep: impl Fn([f32; 3]) -> bool + Sync,
) -> Option<[f32; 3]> {
    let step = grid_step(picture.width(), picture.height());
    let width = picture.width() as usize;
    let transfer = space.transfer();
    let rows: Vec<usize> = (0..picture.height() as usize).step_by(step).collect();
    let (sum, count) = rows
        .into_par_iter()
        .map(|y| {
            let mut sum = [0.0f64; 3];
            let mut count = 0u64;
            for x in (0..width).step_by(step) {
                let e = picture.rgb(y * width + x);
                if keep(e) {
                    for c in 0..3 {
                        sum[c] += f64::from(transfer.decode(e[c]));
                    }
                    count += 1;
                }
            }
            (sum, count)
        })
        .reduce(
            || ([0.0; 3], 0),
            |a, b| (std::array::from_fn(|c| a.0[c] + b.0[c]), a.1 + b.1),
        );
    (count >= MIN_SAMPLES).then(|| sum.map(|s| (s / count as f64) as f32))
}

/// Gray world on the pixels that are neither clipped nor very dark: the white that makes the mean
/// colour neutral, held to a moderate size. No change when too few pixels tell a colour.
pub fn auto_white(picture: &PixelBuf, space: &ColorSpace) -> White {
    let usable = |e: [f32; 3]| {
        let top = e[0].max(e[1]).max(e[2]);
        (DARK..CLIPPED).contains(&top)
    };
    mean_linear(picture, space, usable).map_or_else(White::default, |mean| {
        let (temperature, tint) = white::neutralising(mean, AUTO_WHITE_LIMIT);
        White { temperature, tint }
    })
}

/// The white that makes the pixel `(x, y)` neutral: the mean of a small square around it.
pub fn white_from_point(picture: &PixelBuf, space: &ColorSpace, x: u32, y: u32) -> White {
    let (w, h) = (picture.width() as usize, picture.height() as usize);
    let (x, y) = ((x as usize).min(w - 1), (y as usize).min(h - 1));
    let (x0, x1) = (x.saturating_sub(PICK_RADIUS), (x + PICK_RADIUS).min(w - 1));
    let (y0, y1) = (y.saturating_sub(PICK_RADIUS), (y + PICK_RADIUS).min(h - 1));
    let mut sum = [0.0f64; 3];
    let mut count = 0.0;
    for row in y0..=y1 {
        for column in x0..=x1 {
            let e = picture.rgb(row * w + column);
            for c in 0..3 {
                sum[c] += f64::from(space.transfer().decode(e[c]));
            }
            count += 1.0;
        }
    }
    let mean = sum.map(|s| (s / count) as f32);
    let (temperature, tint) = white::neutralising(mean, 1.0);
    White { temperature, tint }
}

/// What "Enhance" sets: levels from the percentiles, a mild exposure and saturation change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Enhance {
    pub black: f32,
    pub white: f32,
    pub exposure: f32,
    pub saturation: f32,
}

impl Default for Enhance {
    fn default() -> Self {
        Self {
            black: 0.0,
            white: 1.0,
            exposure: 0.0,
            saturation: 0.0,
        }
    }
}

impl Enhance {
    /// Puts the values into `adjustments`.
    pub fn apply_to(&self, adjustments: &mut Adjustments) {
        adjustments.levels.black = self.black;
        adjustments.levels.white = self.white;
        adjustments.exposure = self.exposure;
        adjustments.saturation = self.saturation;
    }
}

/// Share of the stretch to full range that is applied.
const STRETCH: f32 = 0.8;
/// Black never goes above, white never below.
const MAX_BLACK: f32 = 0.15;
const MIN_WHITE: f32 = 0.85;
/// A picture whose middle 99% spans less than this is flat: nothing to enhance.
const MIN_SPAN: f32 = 0.1;
/// Where the mean of the result should lie, encoded.
const TARGET_MEAN: f32 = 0.45;
/// Means within this of the target are left alone.
const MEAN_TOLERANCE: f32 = 0.08;
const MAX_EXPOSURE: f32 = 0.5;

/// Levels from the 0.5% and 99.5% points of the luma, an exposure that moves the mean towards the
/// middle, and a little saturation for pale pictures. A picture that is flat, or already uses
/// the range and sits in the middle, changes by almost nothing.
pub fn auto_enhance(picture: &PixelBuf, space: &ColorSpace) -> Enhance {
    let hist = histogram(picture);
    if hist.total() == 0 {
        return Enhance::default();
    }
    let (low, high) = (hist.percentile(3, 0.005), hist.percentile(3, 0.995));
    if high - low < MIN_SPAN {
        return Enhance::default();
    }
    let black = if low > 0.02 {
        (low * STRETCH).min(MAX_BLACK)
    } else {
        0.0
    };
    let white = if high < 0.98 {
        (1.0 - (1.0 - high) * STRETCH).max(MIN_WHITE)
    } else {
        1.0
    };
    let mean = ((hist.mean(3) - black) / (white - black)).clamp(0.0, 1.0);
    let transfer = space.transfer();
    let exposure = if (mean - TARGET_MEAN).abs() > MEAN_TOLERANCE {
        let ratio = transfer.decode(TARGET_MEAN) / transfer.decode(mean).max(1e-4);
        (0.5 * ratio.log2()).clamp(-MAX_EXPOSURE, MAX_EXPOSURE)
    } else {
        0.0
    };
    Enhance {
        black,
        white,
        exposure,
        saturation: pale_boost(picture),
    }
}

/// How much saturation a picture gets, by how pale it is on average.
fn pale_boost(picture: &PixelBuf) -> f32 {
    let step = grid_step(picture.width(), picture.height());
    let width = picture.width() as usize;
    let rows: Vec<usize> = (0..picture.height() as usize).step_by(step).collect();
    let (sum, count) = rows
        .into_par_iter()
        .map(|y| {
            let (mut sum, mut count) = (0.0f64, 0u64);
            for x in (0..width).step_by(step) {
                let e = picture.rgb(y * width + x);
                let (top, bottom) = (e[0].max(e[1]).max(e[2]), e[0].min(e[1]).min(e[2]));
                if top > DARK {
                    sum += f64::from((top - bottom) / top);
                    count += 1;
                }
            }
            (sum, count)
        })
        .reduce(|| (0.0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    let mean = if count == 0 {
        1.0
    } else {
        (sum / count as f64) as f32
    };
    if mean < 0.03 {
        0.0
    } else if mean < 0.2 {
        0.15
    } else if mean < 0.4 {
        0.08
    } else {
        0.0
    }
}
