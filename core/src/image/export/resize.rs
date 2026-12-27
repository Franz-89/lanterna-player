//! A picture made smaller, by a Lanczos filter as wide as the ratio asks, one side after the other: every
//! old pixel counts, so that a pattern finer than the new pixels fades out rather than coming back
//! as one that was not there. It works in linear light, so that thin bright lines do not darken,
//! and each colour counts for as much as it is opaque, so that what is hidden does not show at the
//! edges.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::convert::Failure;
use crate::image::edit::{ColorSpace, PixelBuf, Samples, Transfer};

#[cfg(test)]
mod tests;

/// How far the filter reaches on each side, in new pixels.
const LOBES: f64 = 3.0;

/// The weight Lanczos gives an old pixel `x` new pixels from the middle of one.
fn lanczos(x: f64) -> f64 {
    let p = std::f64::consts::PI * x.abs();
    if p == 0.0 {
        1.0
    } else if x.abs() < LOBES {
        LOBES * p.sin() * (p / LOBES).sin() / (p * p)
    } else {
        0.0
    }
}

/// The weights of one side: for each new pixel, the old ones it is made of.
struct Taps {
    /// The first old pixel of each new one, and where its weights begin; one more entry ends the
    /// last.
    spans: Vec<(usize, usize)>,
    weights: Vec<f32>,
    longest: usize,
}

impl Taps {
    fn new(from: u32, to: u32) -> Self {
        let ratio = f64::from(from) / f64::from(to);
        let reach = LOBES * ratio;
        let end = i64::from(from) - 1;
        let mut taps = Taps {
            spans: Vec::with_capacity(to as usize + 1),
            weights: Vec::new(),
            longest: 0,
        };
        let mut own = Vec::new();
        for i in 0..to {
            // The middle of the new pixel, counted in old ones.
            let middle = (f64::from(i) + 0.5) * ratio - 0.5;
            let (low, high) = (
                (middle - reach).ceil() as i64,
                (middle + reach).floor() as i64,
            );
            let first = low.clamp(0, end);
            own.clear();
            own.resize((high.clamp(0, end) - first) as usize + 1, 0.0f64);
            // What would fall outside counts for the pixel at the edge.
            for k in low..=high {
                own[(k.clamp(0, end) - first) as usize] += lanczos((k as f64 - middle) / ratio);
            }
            let sum: f64 = own.iter().sum();
            taps.longest = taps.longest.max(own.len());
            taps.spans.push((first as usize, taps.weights.len()));
            taps.weights.extend(own.iter().map(|w| (w / sum) as f32));
        }
        taps.spans.push((0, taps.weights.len()));
        taps
    }

    /// The first old pixel of the new one `i`, and the weights from there on.
    fn of(&self, i: usize) -> (usize, &[f32]) {
        let (first, start) = self.spans[i];
        (first, &self.weights[start..self.spans[i + 1].1])
    }
}

/// The curve the colours of a picture of `space` are averaged with: that of a profile that is not
/// followed is not known here, and that of sRGB averages well.
pub(super) fn curve_of(space: &ColorSpace, followed: bool) -> Transfer {
    if followed {
        space.transfer()
    } else {
        Transfer::Srgb
    }
}

/// The most old pixels one new pixel is made of along a side.
fn most_taps(from: u32, to: u32) -> u64 {
    u64::from(from).min((2.0 * LOBES * f64::from(from) / f64::from(to.max(1))) as u64 + 2)
}

/// The bytes a [`Shrinker`] holds besides the two pictures: the rows it works in, the weights of
/// both sides and the tables of the curve.
pub(crate) fn shrink_memory(from: (u32, u32), to: (u32, u32)) -> u64 {
    const TABLES: u64 = 512 << 10;
    let (across, down) = (most_taps(from.0, to.0), most_taps(from.1, to.1));
    let rows = 16 * (u64::from(from.0) + u64::from(to.0) * (down + 1));
    let weights = 4 * (u64::from(to.0) * across + u64::from(to.1) * down);
    let spans = 16 * (u64::from(to.0) + u64::from(to.1));
    rows + weights + spans + TABLES
}

/// Makes pictures of one size smaller to another, one after the other, with the weights and the
/// memory it works in made once: the frames of an animation share one.
pub(super) struct Shrinker<T> {
    from: (usize, usize),
    to: (usize, usize),
    transfer: Transfer,
    columns: Taps,
    rows: Taps,
    linear: Vec<f32>,
    table: Vec<u8>,
    /// A row of the source in linear light, its colours multiplied by their alpha.
    line: Vec<[f32; 4]>,
    /// The last rows made narrow, as many as one new row is made of.
    window: Vec<[f32; 4]>,
    sum: Vec<[f32; 4]>,
    depth: std::marker::PhantomData<T>,
}

impl<T: Depth> Shrinker<T> {
    /// For pictures of the size `from` made `to`, which is nowhere larger; `transfer` is the curve
    /// of their numbers.
    pub(super) fn new(
        from: (u32, u32),
        to: (u32, u32),
        transfer: Transfer,
    ) -> Result<Self, Failure> {
        if to.0 == 0 || to.1 == 0 || to.0 > from.0 || to.1 > from.1 {
            return Err(Failure::Tool(format!(
                "a picture of {from:?} cannot be made {to:?}"
            )));
        }
        let columns = Taps::new(from.0, to.0);
        let rows = Taps::new(from.1, to.1);
        let width = to.0 as usize;
        Ok(Shrinker {
            from: (from.0 as usize, from.1 as usize),
            to: (width, to.1 as usize),
            transfer,
            linear: transfer.decode_table(T::MAX.index() as u16),
            table: T::table(transfer),
            line: vec![[0.0; 4]; from.0 as usize],
            window: vec![[0.0; 4]; rows.longest * width],
            sum: vec![[0.0; 4]; width],
            columns,
            rows,
            depth: std::marker::PhantomData,
        })
    }

    /// Fills `out` with `source` made smaller; both are rows of `channels`, 3 or 4, of the sizes
    /// given to [`new`](Self::new). A set `cancel` is seen at every row of the source.
    pub(super) fn run(
        &mut self,
        source: &[T],
        channels: usize,
        out: &mut [T],
        cancel: &AtomicBool,
    ) -> Result<(), Failure> {
        let held = |(width, height): (usize, usize)| width * height * channels;
        if !matches!(channels, 3 | 4)
            || source.len() != held(self.from)
            || out.len() != held(self.to)
        {
            return Err(Failure::Tool("a picture of another size".into()));
        }
        if channels == 3 {
            self.filter::<3>(source, out, cancel)
        } else {
            self.filter::<4>(source, out, cancel)
        }
    }

    fn filter<const N: usize>(
        &mut self,
        source: &[T],
        out: &mut [T],
        cancel: &AtomicBool,
    ) -> Result<(), Failure> {
        // Known to be opaque, it stays so to the last bit.
        let opaque = N == 3 || source.as_chunks::<N>().0.iter().all(|p| p[N - 1] == T::MAX);
        let (width, new_width) = (self.from.0, self.to.0);
        let slots = self.rows.longest;
        let mut sources = source.chunks_exact(width * N).enumerate();
        let mut narrowed = 0;
        for (y, out) in out.chunks_exact_mut(new_width * N).enumerate() {
            let (first, weights) = self.rows.of(y);
            while narrowed < first + weights.len() {
                if cancel.load(Ordering::Relaxed) {
                    return Err(Failure::Cancelled);
                }
                let Some((row, pixels)) = sources.next() else {
                    break;
                };
                narrowed += 1;
                for (to, pixel) in self.line.iter_mut().zip(pixels.as_chunks::<N>().0) {
                    let [r, g, b] = [0, 1, 2].map(|c| self.linear[pixel[c].index()]);
                    let a = if N == 3 {
                        1.0
                    } else {
                        pixel[N - 1].index() as f32 / T::SCALE
                    };
                    *to = [r * a, g * a, b * a, a];
                }
                let slot = &mut self.window[row % slots * new_width..][..new_width];
                for (x, to) in slot.iter_mut().enumerate() {
                    let (first, weights) = self.columns.of(x);
                    let mut total = [0.0; 4];
                    for (pixel, weight) in self.line[first..].iter().zip(weights) {
                        add(&mut total, *pixel, *weight);
                    }
                    *to = total;
                }
            }
            self.sum.fill([0.0; 4]);
            for (k, weight) in weights.iter().enumerate() {
                let slot = &self.window[(first + k) % slots * new_width..][..new_width];
                for (sum, pixel) in self.sum.iter_mut().zip(slot) {
                    add(sum, *pixel, *weight);
                }
            }
            for (pixel, total) in out.as_chunks_mut::<N>().0.iter_mut().zip(&self.sum) {
                let [r, g, b, a] = *total;
                // The parts of a filter below zero can take a sum past what a pixel can be: the
                // colour is held between nothing and its alpha, the alpha between 0 and 1.
                let colours = if a > 1e-6 {
                    [r, g, b].map(|c| (c / a).clamp(0.0, 1.0))
                } else {
                    [0.0; 3]
                };
                for (to, light) in pixel.iter_mut().zip(colours) {
                    *to = T::encode(&self.table, self.transfer, light);
                }
                if N == 4 {
                    pixel[N - 1] = if opaque {
                        T::MAX
                    } else {
                        T::alpha(a.clamp(0.0, 1.0))
                    };
                }
            }
        }
        Ok(())
    }
}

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
    fn made<T: Depth>(
        source: &[T],
        from: (u32, u32),
        to: (u32, u32),
        channels: usize,
        transfer: Transfer,
        cancel: &AtomicBool,
    ) -> Result<Vec<T>, Failure> {
        let mut shrinker = Shrinker::<T>::new(from, to, transfer)?;
        let mut out = vec![T::default(); to.0 as usize * to.1 as usize * channels];
        shrinker.run(source, channels, &mut out, cancel)?;
        Ok(out)
    }
    let samples = match pixels.samples() {
        Samples::Eight(v) => Samples::Eight(made(v, from, to, channels, transfer, cancel)?),
        Samples::Sixteen(v) => Samples::Sixteen(made(v, from, to, channels, transfer, cancel)?),
    };
    PixelBuf::new(to.0, to.1, channels, samples).map_err(|e| Failure::Tool(e.to_string()))
}

/// A sample of 8 or 16 bits.
pub(super) trait Depth: Copy + Default + PartialEq {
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

#[inline(always)]
fn add(total: &mut [f32; 4], pixel: [f32; 4], weight: f32) {
    for (total, v) in total.iter_mut().zip(pixel) {
        *total += v * weight;
    }
}
