//! Looking at a picture: the histogram, from a grid of about a million pixels.

use rayon::prelude::*;

use super::pixels::PixelBuf;

/// About this many pixels are looked at.
const SAMPLES: f64 = 1_000_000.0;

/// How many pixels apart the grid is, along both axes.
pub(super) fn grid_step(width: u32, height: u32) -> usize {
    ((f64::from(width) * f64::from(height) / SAMPLES)
        .sqrt()
        .ceil() as usize)
        .max(1)
}

/// Counts of the values 0..=255 of red, green, blue and luma (Rec. 709 on the encoded values).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Histogram {
    pub bins: [[u32; 256]; 4],
}

impl Default for Histogram {
    fn default() -> Self {
        Self {
            bins: [[0; 256]; 4],
        }
    }
}

impl Histogram {
    /// Pixels counted.
    pub fn total(&self) -> u64 {
        self.bins[3].iter().map(|&n| u64::from(n)).sum()
    }

    /// The value (0 to 1) below which `fraction` of the pixels of `channel` (0 red, 1 green, 2 blue,
    /// 3 luma) lie.
    pub fn percentile(&self, channel: usize, fraction: f32) -> f32 {
        let bins = &self.bins[channel.min(3)];
        let total: u64 = bins.iter().map(|&n| u64::from(n)).sum();
        let wanted = (total as f64 * f64::from(fraction)).ceil() as u64;
        let mut seen = 0u64;
        for (value, &n) in bins.iter().enumerate() {
            seen += u64::from(n);
            if seen >= wanted.max(1) {
                return value as f32 / 255.0;
            }
        }
        1.0
    }

    /// The mean value (0 to 1) of `channel`.
    pub fn mean(&self, channel: usize) -> f32 {
        let bins = &self.bins[channel.min(3)];
        let total: u64 = bins.iter().map(|&n| u64::from(n)).sum();
        if total == 0 {
            return 0.0;
        }
        let sum: u64 = bins
            .iter()
            .enumerate()
            .map(|(v, &n)| v as u64 * u64::from(n))
            .sum();
        (sum as f64 / total as f64 / 255.0) as f32
    }
}

/// The histogram of `picture`, from every Nth pixel.
pub fn histogram(picture: &PixelBuf) -> Histogram {
    let step = grid_step(picture.width(), picture.height());
    let width = picture.width() as usize;
    let rows: Vec<usize> = (0..picture.height() as usize).step_by(step).collect();
    // Plain vectors travel through the parallel iterator, not 4 KiB arrays copied at every level.
    let counts = rows
        .into_par_iter()
        .fold(
            || vec![0u32; 4 * 256],
            |mut bins, y| {
                for x in (0..width).step_by(step) {
                    let [r, g, b] = picture.rgb8(y * width + x);
                    let luma =
                        (u32::from(r) * 54 + u32::from(g) * 183 + u32::from(b) * 19 + 128) >> 8;
                    bins[usize::from(r)] += 1;
                    bins[256 + usize::from(g)] += 1;
                    bins[512 + usize::from(b)] += 1;
                    bins[768 + luma.min(255) as usize] += 1;
                }
                bins
            },
        )
        .reduce(
            || vec![0u32; 4 * 256],
            |mut a, b| {
                for (v, o) in a.iter_mut().zip(b) {
                    *v += o;
                }
                a
            },
        );
    let mut bins = [[0u32; 256]; 4];
    for (row, chunk) in bins.iter_mut().zip(counts.chunks(256)) {
        row.copy_from_slice(chunk);
    }
    Histogram { bins }
}
