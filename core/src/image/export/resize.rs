//! A picture made smaller. Each new pixel is the mean of the whole area of the old ones it covers,
//! so that nothing is skipped and no pattern appears that was not there. The mean is taken in
//! linear light, so that thin bright lines do not darken, and each colour counts for as much as it
//! is opaque, so that what is hidden does not show at the edges.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::convert::Failure;
use crate::image::edit::{PixelBuf, Samples, Transfer};

#[cfg(test)]
mod tests;

/// `pixels` at the size `to`, which is nowhere larger than theirs. `transfer` is the curve of
/// their numbers. A set `cancel` is seen at every row of the source.
pub(super) fn shrink(
    pixels: PixelBuf,
    to: (u32, u32),
    transfer: Transfer,
    cancel: &AtomicBool,
) -> Result<PixelBuf, Failure> {
    let from = (pixels.width(), pixels.height());
    let channels = pixels.channels();
    if to == from {
        return Ok(pixels);
    }
    if to.0 == 0 || to.1 == 0 || to.0 > from.0 || to.1 > from.1 {
        return Err(Failure::Tool(format!(
            "a picture of {from:?} cannot be made {to:?}"
        )));
    }
    let samples = match pixels.samples() {
        Samples::Eight(v) => Samples::Eight(mean(v, from, to, channels, transfer, cancel)?),
        Samples::Sixteen(v) => Samples::Sixteen(mean(v, from, to, channels, transfer, cancel)?),
    };
    PixelBuf::new(to.0, to.1, channels, samples).map_err(|e| Failure::Tool(e.to_string()))
}

/// A sample of 8 or 16 bits.
trait Depth: Copy + Default + PartialEq {
    const MAX: Self;
    const SCALE: f32;
    fn index(self) -> usize;
    /// What [`encode`](Self::encode) looks in.
    fn table(transfer: Transfer) -> Vec<u8>;
    /// The number in the file of a linear light from 0 to 1.
    fn encode(table: &[u8], transfer: Transfer, light: f32) -> Self;
    fn alpha(a: f32) -> Self;
}

impl Depth for u8 {
    const MAX: Self = u8::MAX;
    const SCALE: f32 = 255.0;

    fn index(self) -> usize {
        usize::from(self)
    }

    /// By the square root of the light, which is fine enough near black for every curve.
    fn table(transfer: Transfer) -> Vec<u8> {
        (0..=u16::MAX)
            .map(|i| {
                let root = f32::from(i) / 65_535.0;
                (transfer.encode(root * root) * 255.0 + 0.5) as u8
            })
            .collect()
    }

    fn encode(table: &[u8], _: Transfer, light: f32) -> Self {
        table[(light.clamp(0.0, 1.0).sqrt() * 65_535.0 + 0.5) as usize]
    }

    fn alpha(a: f32) -> Self {
        (a * Self::SCALE + 0.5) as u8
    }
}

impl Depth for u16 {
    const MAX: Self = u16::MAX;
    const SCALE: f32 = 65_535.0;

    fn index(self) -> usize {
        usize::from(self)
    }

    // A table would have to be far longer than the pictures made: the curve is computed.
    fn table(_: Transfer) -> Vec<u8> {
        Vec::new()
    }

    fn encode(_: &[u8], transfer: Transfer, light: f32) -> Self {
        (transfer.encode(light.min(1.0)) * Self::SCALE + 0.5) as u16
    }

    fn alpha(a: f32) -> Self {
        (a * Self::SCALE + 0.5) as u16
    }
}

/// The old pixels of a row one new pixel covers: the first and the last in part, those between
/// whole.
struct Span {
    first: usize,
    last: usize,
    head: f32,
    tail: f32,
}

fn mean<T: Depth>(
    source: &[T],
    from: (u32, u32),
    to: (u32, u32),
    channels: usize,
    transfer: Transfer,
    cancel: &AtomicBool,
) -> Result<Vec<T>, Failure> {
    let linear: Vec<f32> = (0..=T::MAX.index())
        .map(|v| transfer.decode(v as f32 / T::SCALE))
        .collect();
    // Known to be opaque, it stays so to the last bit.
    let opaque = channels == 3 || source.as_chunks::<4>().0.iter().all(|p| p[3] == T::MAX);
    if channels == 3 {
        rows::<T, 3>(source, from, to, &linear, opaque, transfer, cancel)
    } else {
        rows::<T, 4>(source, from, to, &linear, opaque, transfer, cancel)
    }
}

/// The new picture, a row of the old one at a time: what is held besides the two pictures is two
/// rows.
fn rows<T: Depth, const N: usize>(
    source: &[T],
    (width, height): (u32, u32),
    (new_width, new_height): (u32, u32),
    linear: &[f32],
    opaque: bool,
    transfer: Transfer,
    cancel: &AtomicBool,
) -> Result<Vec<T>, Failure> {
    // In units of which an old pixel has `new` and a new one `old`, so that both are whole.
    let (old, new) = (u64::from(width), u64::from(new_width));
    let spans: Vec<Span> = (0..new)
        .map(|i| {
            let (start, end) = (i * old, (i + 1) * old);
            let (first, last) = (start / new, (end - 1) / new);
            let share = |k: u64| (((k + 1) * new).min(end) - (k * new).max(start)) as f32;
            Span {
                first: first as usize,
                last: last as usize,
                head: share(first) / old as f32,
                tail: if last > first {
                    share(last) / old as f32
                } else {
                    0.0
                },
            }
        })
        .collect();
    let whole = new as f32 / old as f32;
    let table = T::table(transfer);
    let load = |pixel: &[T]| {
        let [r, g, b] = [0, 1, 2].map(|c| linear[pixel[c].index()]);
        if N == 3 {
            return [r, g, b, 1.0];
        }
        let a = if opaque {
            1.0
        } else {
            pixel[3].index() as f32 / T::SCALE
        };
        [r * a, g * a, b * a, a]
    };

    let mut out = vec![T::default(); new_width as usize * new_height as usize * N];
    let mut lines = out.chunks_exact_mut(new_width as usize * N);
    let mut line = vec![[0.0f32; 4]; new_width as usize];
    let mut sum = vec![[0.0f32; 4]; new_width as usize];
    let (old, new) = (u64::from(height), u64::from(new_height));
    let mut row = 0;
    for (y, pixels) in source.chunks_exact(width as usize * N).enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(Failure::Cancelled);
        }
        let pixels = pixels.as_chunks::<N>().0;
        for (to, span) in line.iter_mut().zip(&spans) {
            let mut total = load(&pixels[span.first]).map(|v| v * span.head);
            if span.last > span.first {
                for pixel in &pixels[span.first + 1..span.last] {
                    add(&mut total, load(pixel), whole);
                }
                add(&mut total, load(&pixels[span.last]), span.tail);
            }
            *to = total;
        }
        // The share of this row in the new one being summed, and in the next.
        let (start, end) = (y as u64 * new, (y as u64 + 1) * new);
        let limit = (row + 1) * old;
        let share = (end.min(limit) - start) as f32 / old as f32;
        for (sum, line) in sum.iter_mut().zip(&line) {
            add(sum, *line, share);
        }
        if end < limit {
            continue;
        }
        if let Some(out) = lines.next() {
            for (pixel, total) in out.as_chunks_mut::<N>().0.iter_mut().zip(&sum) {
                let [r, g, b, a] = *total;
                let colours = if a > 0.0 {
                    [r / a, g / a, b / a]
                } else {
                    [0.0; 3]
                };
                for (to, light) in pixel.iter_mut().zip(colours) {
                    *to = T::encode(&table, transfer, light);
                }
                if N == 4 {
                    pixel[3] = if opaque { T::MAX } else { T::alpha(a) };
                }
            }
        }
        let rest = (end - limit) as f32 / old as f32;
        for (sum, line) in sum.iter_mut().zip(&line) {
            *sum = line.map(|v| v * rest);
        }
        row += 1;
    }
    Ok(out)
}

#[inline(always)]
fn add(total: &mut [f32; 4], pixel: [f32; 4], weight: f32) {
    for (total, v) in total.iter_mut().zip(pixel) {
        *total += v * weight;
    }
}
