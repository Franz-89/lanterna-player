//! GIF: the colours themselves when they are few, else a palette made by median cut and refined,
//! with the differences spread over the neighbours (Floyd-Steinberg). Transparency is on or off.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

use crate::convert::Failure;

use super::{Raster, Watched, running};

/// Bits of each channel by which the nearest palette colour is remembered.
const CACHE_BITS: u32 = 6;
/// The size of a code LZW starts from, for indices of 8 bits.
const LZW_BITS: u8 = 8;
/// Cells of the colour cube between two looks at the cancel.
const BINS_AT_ONCE: usize = 4096;
/// Pixels counted between two looks at the cancel.
const PIXELS_AT_ONCE: usize = 1 << 16;
/// Alpha below this is transparent.
const SEEN: u8 = 128;
/// Most of the difference a pixel takes over from its neighbours, so that a colour the palette
/// misses does not build up into specks of another.
const MOST_OWED: i32 = 32;
/// Times the palette of the cut moves to the middle of the colours nearest to each entry.
const REFINEMENTS: usize = 3;

pub(super) struct Gif {
    pub(super) bytes: Vec<u8>,
    /// The picture had more colours than the palette.
    pub(super) colours_lost: bool,
    /// Some pixel was neither opaque nor transparent.
    pub(super) partial_alpha: bool,
}

/// The pixels of a picture as indices into a palette of its own.
pub(in crate::image::export) struct Indexed {
    pub(in crate::image::export) indices: Vec<u8>,
    /// RGB of each index.
    pub(in crate::image::export) palette: Vec<u8>,
    /// The index of the pixels that are not there.
    pub(in crate::image::export) transparent: Option<u8>,
    /// There were more colours than the palette holds.
    pub(in crate::image::export) colours_lost: bool,
}

/// The pixels of `data`, 8 bit RGB or RGBA rows `width` wide in sRGB, with a palette for them.
/// With `hole` the palette has a transparent index even when no pixel takes it.
pub(in crate::image::export) fn index(
    data: &[u8],
    channels: usize,
    width: usize,
    hole: bool,
    cancel: &AtomicBool,
) -> Result<Indexed, Failure> {
    running(cancel)?;
    let height = data.len() / (width * channels);
    let alpha = |p: &[u8]| if channels == 4 { p[3] } else { u8::MAX };
    // The last index, when some pixel is transparent or one is asked for.
    let holes = hole || (channels == 4 && data.chunks_exact(channels).any(|p| alpha(p) < SEEN));
    running(cancel)?;
    let room = if holes { 255 } else { 256 };

    let mut exact: HashMap<[u8; 3], u8> = HashMap::new();
    let mut palette: Vec<u8> = Vec::with_capacity(768);
    let mut few = true;
    for p in data.chunks_exact(channels).filter(|p| alpha(p) >= SEEN) {
        let colour = [p[0], p[1], p[2]];
        if !exact.contains_key(&colour) {
            if exact.len() == room {
                few = false;
                break;
            }
            exact.insert(colour, exact.len() as u8);
            palette.extend_from_slice(&colour);
        }
    }

    let transparent = holes.then_some(if few { exact.len() } else { room } as u8);
    let mut indices = vec![transparent.unwrap_or(0); width * height];
    if few {
        for (index, p) in indices.iter_mut().zip(data.chunks_exact(channels)) {
            if alpha(p) >= SEEN {
                *index = exact[&[p[0], p[1], p[2]]];
            }
        }
    } else {
        let seen = data.chunks_exact(channels).filter(|p| alpha(p) >= SEEN);
        let histogram = histogram(seen, cancel)?;
        palette = learnt(&histogram, room, cancel)?;
        dither(data, channels, width, &palette, &mut indices, cancel)?;
    }
    if transparent.is_some() {
        palette.extend_from_slice(&[0; 3]);
    }

    Ok(Indexed {
        indices,
        palette,
        transparent,
        colours_lost: !few,
    })
}

/// The indices compressed as a GIF holds them, the size of the first code in front.
pub(in crate::image::export) fn lzw(
    indices: &[u8],
    cancel: &AtomicBool,
) -> Result<Vec<u8>, Failure> {
    // Compressed here, a piece at a time: the crate does it in one call that cannot be stopped.
    let mut buffer = vec![LZW_BITS];
    let watched = Watched {
        inner: indices,
        cancel,
    };
    let packed = weezl::encode::Encoder::new(weezl::BitOrder::Lsb, LZW_BITS)
        .into_stream(&mut buffer)
        .encode_all(std::io::BufReader::with_capacity(64 * 1024, watched))
        .status;
    running(cancel)?;
    packed.map_err(|e| Failure::Tool(format!("LZW: {e}")))?;
    Ok(buffer)
}

/// The file of `raster`, which is 8 bit RGB or RGBA in sRGB.
pub(super) fn encode(raster: &Raster, cancel: &AtomicBool) -> Result<Gif, Failure> {
    running(cancel)?;
    let (data, channels) = (raster.bytes(), raster.channels);
    let (width, height) = (raster.width as usize, raster.height as usize);
    let partial_alpha = channels == 4
        && data
            .chunks_exact(channels)
            .any(|p| !matches!(p[3], 0 | u8::MAX));
    let Indexed {
        indices,
        palette,
        transparent,
        colours_lost,
    } = index(data, channels, width, false, cancel)?;
    let buffer = lzw(&indices, cancel)?;
    let mut bytes = Vec::new();
    let fail = |e: ::gif::EncodingError| Failure::Tool(format!("GIF encoder: {e}"));
    let (width, height) = (width as u16, height as u16);
    let mut encoder = ::gif::Encoder::new(&mut bytes, width, height, &[]).map_err(fail)?;
    encoder
        .write_lzw_pre_encoded_frame(&::gif::Frame {
            width,
            height,
            buffer: buffer.into(),
            palette: Some(palette),
            transparent,
            ..Default::default()
        })
        .map_err(fail)?;
    encoder
        .into_inner()
        .map_err(|e| Failure::Tool(format!("GIF encoder: {e}")))?;
    Ok(Gif {
        bytes,
        colours_lost,
        partial_alpha,
    })
}

/// The pixels of one cell of the colour cube.
#[derive(Clone, Copy, Default)]
struct Bin {
    count: u64,
    sum: [u64; 3],
}

impl Bin {
    fn add(&mut self, other: &Bin) {
        self.count += other.count;
        for c in 0..3 {
            self.sum[c] += other.sum[c];
        }
    }

    fn mean(&self) -> [u8; 3] {
        self.sum
            .map(|sum| ((sum + self.count / 2) / self.count.max(1)) as u8)
    }
}

/// The cells of the colour cube that have pixels.
fn histogram<'a>(
    pixels: impl Iterator<Item = &'a [u8]>,
    cancel: &AtomicBool,
) -> Result<Vec<Bin>, Failure> {
    let shift = 8 - CACHE_BITS;
    let mut cube = vec![Bin::default(); 1 << (3 * CACHE_BITS)];
    for (i, p) in pixels.enumerate() {
        if i % PIXELS_AT_ONCE == 0 {
            running(cancel)?;
        }
        let cell = p[..3].iter().fold(0usize, |cell, v| {
            (cell << CACHE_BITS) | usize::from(*v >> shift)
        });
        cube[cell].add(&Bin {
            count: 1,
            sum: [p[0].into(), p[1].into(), p[2].into()],
        });
    }
    cube.retain(|bin| bin.count > 0);
    Ok(cube)
}

/// A palette of at most `room` colours for `bins`.
fn learnt(bins: &[Bin], room: usize, cancel: &AtomicBool) -> Result<Vec<u8>, Failure> {
    let mut palette = cut(bins.to_vec(), room, cancel)?;
    for _ in 0..REFINEMENTS {
        running(cancel)?;
        let mut near = vec![Bin::default(); palette.len() / 3];
        let nearest = Nearest::new(&palette);
        for bins in bins.chunks(BINS_AT_ONCE) {
            running(cancel)?;
            for bin in bins {
                near[usize::from(nearest.of(bin.mean().map(i32::from)))].add(bin);
            }
        }
        for (entry, near) in palette.as_chunks_mut::<3>().0.iter_mut().zip(&near) {
            if near.count > 0 {
                entry.copy_from_slice(&near.mean());
            }
        }
    }
    Ok(palette)
}

/// Median cut: the box with most pixels over its longest side is halved until there are `room`.
fn cut(mut bins: Vec<Bin>, room: usize, cancel: &AtomicBool) -> Result<Vec<u8>, Failure> {
    // Which channel a box spans most, and how much it weighs.
    let measure = |bins: &[Bin]| {
        let side = |c: usize| {
            let values = bins.iter().map(|bin| bin.mean()[c]);
            let (low, high) = values.fold((u8::MAX, 0), |(l, h), v| (l.min(v), h.max(v)));
            u64::from(high.saturating_sub(low))
        };
        let channel = (0..3).max_by_key(|c| side(*c)).unwrap_or(0);
        let count: u64 = bins.iter().map(|bin| bin.count).sum();
        (count * side(channel), channel)
    };
    let mut boxes = vec![(measure(&bins), 0..bins.len())];
    while boxes.len() < room {
        running(cancel)?;
        let widest = boxes
            .iter()
            .enumerate()
            .filter(|(_, (_, span))| span.len() > 1)
            .max_by_key(|(_, ((weight, _), _))| *weight);
        let Some((at, ((_, channel), span))) = widest.map(|(at, b)| (at, b.clone())) else {
            break;
        };
        let part = &mut bins[span.clone()];
        part.sort_unstable_by_key(|bin| bin.mean()[channel]);
        let half: u64 = part.iter().map(|bin| bin.count).sum::<u64>() / 2;
        let mut passed = 0;
        let middle = part
            .iter()
            .position(|bin| {
                passed += bin.count;
                passed > half
            })
            .unwrap_or(0)
            .clamp(1, part.len() - 1)
            + span.start;
        boxes[at] = (measure(&bins[span.start..middle]), span.start..middle);
        boxes.push((measure(&bins[middle..span.end]), middle..span.end));
    }
    Ok(boxes
        .into_iter()
        .flat_map(|(_, span)| {
            let mut all = Bin::default();
            bins[span].iter().for_each(|bin| all.add(bin));
            all.mean()
        })
        .collect())
}

/// The palette in the order of its greens, for the search of the nearest colour.
pub(super) struct Nearest {
    /// Green, red, blue and the index in the palette.
    by_green: Vec<([i32; 3], u8)>,
}

impl Nearest {
    pub(super) fn new(palette: &[u8]) -> Self {
        let entries = palette.as_chunks::<3>().0.iter().enumerate();
        let mut by_green: Vec<([i32; 3], u8)> = entries
            .map(|(i, p)| ([p[1].into(), p[0].into(), p[2].into()], i as u8))
            .collect();
        by_green.sort_unstable_by_key(|(colour, _)| colour[0]);
        Nearest { by_green }
    }

    /// The index of the entry nearest to the red, green and blue of `colour`; of those as near,
    /// the first of the palette.
    pub(super) fn of(&self, [r, g, b]: [i32; 3]) -> u8 {
        let mut best = (i32::MAX, 0);
        // The eye weighs green most and blue least. The greens are looked at from the one of the
        // colour outwards, each way until green alone is farther than the best.
        let mut look = |&([green, red, blue], index): &([i32; 3], u8)| {
            let green = 6 * (g - green) * (g - green);
            if green > best.0 {
                return false;
            }
            let found = (
                green + 3 * (r - red) * (r - red) + (b - blue) * (b - blue),
                index,
            );
            best = best.min(found);
            true
        };
        let from = self.by_green.partition_point(|(colour, _)| colour[0] < g);
        let (under, over) = self.by_green.split_at(from);
        over.iter().take_while(|entry| look(entry)).for_each(drop);
        under
            .iter()
            .rev()
            .take_while(|entry| look(entry))
            .for_each(drop);
        best.1
    }
}

/// Fills `indices` with the palette colour of each pixel that is seen; the others stay.
fn dither(
    data: &[u8],
    channels: usize,
    width: usize,
    palette: &[u8],
    indices: &mut [u8],
    cancel: &AtomicBool,
) -> Result<(), Failure> {
    let mut cache = vec![u16::MAX; 1 << (3 * CACHE_BITS)];
    let nearest = Nearest::new(palette);
    // The error owed to the row being done and to the next, in sixteenths, with a pixel to spare
    // on each side.
    let mut here = vec![[0i32; 3]; width + 2];
    let mut next = here.clone();
    for (y, (row, out)) in data
        .chunks_exact(width * channels)
        .zip(indices.chunks_exact_mut(width))
        .enumerate()
    {
        running(cancel)?;
        // Every other row goes backwards, so that the error does not drift to one side.
        let backwards = y % 2 == 1;
        for step in 0..width {
            let x = if backwards { width - 1 - step } else { step };
            let p = &row[x * channels..(x + 1) * channels];
            if channels == 4 && p[3] < SEEN {
                continue;
            }
            let wanted = [0, 1, 2].map(|c| {
                let owed = (here[x + 1][c] / 16).clamp(-MOST_OWED, MOST_OWED);
                (i32::from(p[c]) + owed).clamp(0, 255)
            });
            let shift = 8 - CACHE_BITS;
            let cell = wanted.iter().fold(0usize, |cell, v| {
                (cell << CACHE_BITS) | (*v >> shift) as usize
            });
            if cache[cell] == u16::MAX {
                let middle = wanted.map(|v| (v >> shift << shift) + (1 << shift >> 1));
                cache[cell] = u16::from(nearest.of(middle));
            }
            let index = cache[cell] as u8;
            out[x] = index;
            let got = &palette[usize::from(index) * 3..][..3];
            let (ahead, behind) = if backwards { (x, x + 2) } else { (x + 2, x) };
            for c in 0..3 {
                let error = wanted[c] - i32::from(got[c]);
                here[ahead][c] += error * 7;
                next[behind][c] += error * 3;
                next[x + 1][c] += error * 5;
                next[ahead][c] += error;
            }
        }
        std::mem::swap(&mut here, &mut next);
        next.fill([0; 3]);
    }
    Ok(())
}
