//! The renderer: geometry and colour chain over a whole picture on every core, with tables.

use std::sync::atomic::{AtomicBool, Ordering};

use rayon::prelude::*;

use super::chain::Chain;
use super::pixels::{PixelBuf, Sample, Samples};
use super::sample::bicubic;
use crate::error::{CoreError, Result};
use crate::image::convert::check_dimensions;

/// Largest output, in bytes.
const MAX_OUTPUT_BYTES: usize = 2 * 1024 * 1024 * 1024;

impl Chain {
    /// The edited picture: same depth and channels as `source`, alpha untouched (empty corners of
    /// a straightened picture get alpha 0). Stops with [`CoreError::Cancelled`] soon after
    /// `cancel` is set. The memory is checked before it is allocated.
    pub fn render(&self, source: &PixelBuf, cancel: &AtomicBool) -> Result<PixelBuf> {
        if self.geometry.source() != (source.width(), source.height()) {
            return Err(CoreError::InvalidArgument(
                "the picture is not the size the chain was made for".into(),
            ));
        }
        let (width, height) = self.geometry.size();
        check_dimensions(width, height)?;
        let channels = source.channels();
        let sample_bytes = match source.samples() {
            Samples::Eight(_) => 1,
            Samples::Sixteen(_) => 2,
        };
        let count = (width as usize)
            .checked_mul(height as usize)
            .and_then(|p| p.checked_mul(channels))
            .filter(|n| n.saturating_mul(sample_bytes) <= MAX_OUTPUT_BYTES)
            .ok_or_else(|| CoreError::Io("edited picture is too large".into()))?;
        let samples = match source.samples() {
            Samples::Eight(data) => Samples::Eight(self.render_as(data, source, count, cancel)?),
            Samples::Sixteen(data) => {
                Samples::Sixteen(self.render_as(data, source, count, cancel)?)
            }
        };
        if cancel.load(Ordering::Relaxed) {
            return Err(CoreError::Cancelled);
        }
        PixelBuf::new(width, height, channels, samples)
    }

    fn render_as<T: Sample>(
        &self,
        data: &[T],
        source: &PixelBuf,
        count: usize,
        cancel: &AtomicBool,
    ) -> Result<Vec<T>> {
        let mut out: Vec<T> = Vec::new();
        out.try_reserve_exact(count)
            .map_err(|_| CoreError::Io("not enough memory for the edited picture".into()))?;
        out.resize(count, T::default());
        let (width, height) = self.geometry.size();
        let columns: Vec<f32> = (0..width)
            .map(|x| (x as f32 + 0.5) / width as f32)
            .collect();
        let row_len = width as usize * source.channels();
        out.par_chunks_mut(row_len).enumerate().for_each_init(
            || Row::new(width as usize),
            |row, (y, out)| {
                if !cancel.load(Ordering::Relaxed) {
                    let down = (y as f32 + 0.5) / height as f32;
                    self.render_row(data, source, y as u32, (&columns, down), row, out);
                }
            },
        );
        Ok(out)
    }

    /// One row: the source pixels into `row`, the stages over it, then out.
    fn render_row<T: Sample>(
        &self,
        data: &[T],
        source: &PixelBuf,
        y: u32,
        (columns, down): (&[f32], f32),
        row: &mut Row,
        out: &mut [T],
    ) {
        let channels = source.channels();
        let (sw, sh) = (source.width() as usize, source.height() as usize);
        let colour = self.stages.any();
        if self.geometry.is_lossless() {
            // One source pixel per output pixel, a fixed step apart along the row.
            let first = self.geometry.source_position(0, y);
            let next = self.geometry.source_position(1, y);
            let step = (next.1 - first.1) as isize * sw as isize + (next.0 - first.0) as isize;
            let start = (first.1 as usize * sw + first.0 as usize) as isize;
            let at = |x: usize| (start + x as isize * step) as usize * channels;
            if !colour {
                for (x, px) in out.chunks_exact_mut(channels).enumerate() {
                    px.copy_from_slice(&data[at(x)..at(x) + channels]);
                }
                return;
            }
            for x in 0..columns.len() {
                let i = at(x);
                row.lanes[0][x] = data[i].get();
                row.lanes[1][x] = data[i + 1].get();
                row.lanes[2][x] = data[i + 2].get();
            }
            self.colour_row(row, columns, down);
            for (x, px) in out.chunks_exact_mut(channels).enumerate() {
                for c in 0..3 {
                    px[c] = T::put(row.lanes[c][x]);
                }
                if channels == 4 {
                    px[3] = data[at(x) + 3];
                }
            }
            return;
        }
        for x in 0..columns.len() {
            let at = self.geometry.source_position(x as u32, y);
            let p = bicubic(data, (sw, sh), channels, at);
            for c in 0..3 {
                row.lanes[c][x] = p[c];
            }
            row.alpha[x] = if self.geometry.contains(at) {
                p[3]
            } else {
                0.0
            };
        }
        if colour {
            self.colour_row(row, columns, down);
        }
        for (x, px) in out.chunks_exact_mut(channels).enumerate() {
            for c in 0..3 {
                px[c] = T::put(row.lanes[c][x]);
            }
            if channels == 4 {
                px[3] = T::put(row.alpha[x]);
            }
        }
    }

    fn colour_row(&self, row: &mut Row, columns: &[f32], down: f32) {
        let [r, g, b] = &mut row.lanes;
        self.run(&mut [r, g, b], columns, down);
    }
}

/// The values of one row while the stages work on it.
struct Row {
    lanes: [Vec<f32>; 3],
    alpha: Vec<f32>,
}

impl Row {
    fn new(width: usize) -> Self {
        Self {
            lanes: std::array::from_fn(|_| vec![0.0; width]),
            alpha: vec![0.0; width],
        }
    }
}
