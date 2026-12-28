//! Turns a decoded picture upright: the EXIF orientation applied to the pixels.

use rayon::prelude::*;

use crate::error::Result;
use crate::image::edit::{PixelBuf, Samples};
use crate::image::orientation::swaps_sides;

/// Where the pixel at (`x`, `y`) of the upright picture comes from in a picture of `width` x
/// `height` stored with `orientation` (`1..=8`, as EXIF numbers them).
fn source_of(
    orientation: u8,
    (x, y): (usize, usize),
    (width, height): (usize, usize),
) -> (usize, usize) {
    match orientation {
        2 => (width - 1 - x, y),
        3 => (width - 1 - x, height - 1 - y),
        4 => (x, height - 1 - y),
        5 => (y, x),
        6 => (y, height - 1 - x),
        7 => (width - 1 - y, height - 1 - x),
        8 => (width - 1 - y, x),
        _ => (x, y),
    }
}

/// The picture as it is meant to be seen. Orientation 1, or a number that is no orientation, gives
/// the picture itself.
pub(in crate::image) fn upright(pixels: PixelBuf, orientation: u8) -> Result<PixelBuf> {
    if !(2..=8).contains(&orientation) {
        return Ok(pixels);
    }
    let (width, height) = (pixels.width() as usize, pixels.height() as usize);
    let (out_width, out_height) = if swaps_sides(orientation) {
        (height, width)
    } else {
        (width, height)
    };
    let channels = pixels.channels();
    let samples = match pixels.samples() {
        Samples::Eight(v) => Samples::Eight(turned(v, channels, orientation, (width, height))),
        Samples::Sixteen(v) => Samples::Sixteen(turned(v, channels, orientation, (width, height))),
    };
    PixelBuf::new(out_width as u32, out_height as u32, channels, samples)
}

fn turned<T: Copy + Default + Send + Sync>(
    data: &[T],
    channels: usize,
    orientation: u8,
    (width, height): (usize, usize),
) -> Vec<T> {
    let out_width = if swaps_sides(orientation) {
        height
    } else {
        width
    };
    let mut out = vec![T::default(); data.len()];
    out.par_chunks_mut(out_width * channels)
        .enumerate()
        .for_each(|(y, row)| turn_row(data, row, y, channels, orientation, (width, height)));
    out
}

/// The row `y` of the upright picture.
fn turn_row<T: Copy>(
    data: &[T],
    row: &mut [T],
    y: usize,
    channels: usize,
    orientation: u8,
    (width, height): (usize, usize),
) {
    for (x, px) in row.chunks_exact_mut(channels).enumerate() {
        let (sx, sy) = source_of(orientation, (x, y), (width, height));
        let at = (sy * width + sx) * channels;
        px.copy_from_slice(&data[at..at + channels]);
    }
}

/// The samples of `data`, a picture of `width` x `height`, turned upright into `out` of the same
/// length, on the calling thread only.
pub(in crate::image) fn turn_here<T: Copy>(
    data: &[T],
    channels: usize,
    orientation: u8,
    (width, height): (usize, usize),
    out: &mut [T],
) {
    let out_width = if swaps_sides(orientation) {
        height
    } else {
        width
    };
    let rows = out.chunks_exact_mut(out_width * channels);
    for (y, row) in rows.enumerate() {
        turn_row(data, row, y, channels, orientation, (width, height));
    }
}
