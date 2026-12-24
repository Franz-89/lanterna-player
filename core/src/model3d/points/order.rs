//! The order points are stored in: any prefix of the stored points is an even sample of the cloud,
//! at the scale of single points, along a scan line and across lines.
//!
//! A scan is written in the order it was taken, so its first million points are one slab of the
//! scene, and a run of consecutive points is a piece of one scan line. The points are dealt into
//! 64 layers, each written whole after the other. Block `b` of 64 consecutive points gives one
//! point to every layer: the point at place `j` goes to layer `reverse6(j + offset(b))`, where
//! `reverse6` reverses the 6 bits (van der Corput) and `offset(b)` is a golden-ratio sequence, so
//! that scan lines whose length is a multiple of 64 do not give columns. A prefix of `k` layers
//! takes in each block the places `reverse6(0..k) - offset(b)`: an even sample of the block, shifted
//! from block to block. Within a layer the points keep the file order. The permutation is a
//! bijection, the same for any thread count, and each output layer is written in one sequential run.

use rayon::prelude::*;

use super::{Point, SPREAD_ABOVE};

/// Points that make a block: also the number of layers.
const BLOCK: usize = 64;

/// The golden ratio's fractional part, the step of the offsets.
const GOLDEN: f64 = 0.618_033_988_749_894_9;

/// Reverses the six low bits of `v`.
fn reverse6(v: usize) -> usize {
    usize::from((v as u8).reverse_bits() >> 2)
}

/// The shift of the places of block `b`.
fn offset(b: usize) -> usize {
    ((b as f64 * GOLDEN).fract() * BLOCK as f64) as usize % BLOCK
}

/// The points in the even order. A cloud no bigger than [`SPREAD_ABOVE`] is always drawn whole, so
/// its order is left as it is.
pub(crate) fn spread(points: Vec<Point>) -> Vec<Point> {
    let n = points.len();
    let blocks = n / BLOCK;
    if n <= SPREAD_ABOVE || blocks < 2 {
        return points;
    }
    let offsets: Vec<u8> = (0..blocks).map(|b| offset(b) as u8).collect();
    let dealt = blocks * BLOCK;
    // Layer `l` is output run `l * blocks ..`; its point of block `b` sits at place
    // `reverse6(l) - offset(b)` (reverse6 undoes itself). The short block at the end stays last.
    (0..dealt)
        .into_par_iter()
        .with_min_len(1 << 14)
        .map(|k| {
            let (layer, b) = (k / blocks, k % blocks);
            let place = (reverse6(layer) + BLOCK - usize::from(offsets[b])) % BLOCK;
            points[b * BLOCK + place]
        })
        .chain(points[dealt..].par_iter().copied())
        .collect()
}
