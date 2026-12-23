//! The order points are stored in: any prefix of the stored points is an even sample of the cloud.
//!
//! A scan is written in the order it was taken, so its first million points are one slab of the
//! scene. Blocks of 64 consecutive points are dealt out in the order of the van der Corput sequence
//! (the bits of the block number, reversed): block `j` of the output is block `reverse(j)` of the
//! input, numbers that are past the last block skipped. Any run of output blocks is spread evenly
//! over the input (no gap is much more than twice the ideal one), the permutation is a bijection,
//! it is the same for any thread count, and a block is still read in one go.

use rayon::prelude::*;

use super::{Point, SPREAD_ABOVE};

/// Points that stay together.
const BLOCK: usize = 64;

/// The input block each output block is taken from.
fn block_order(blocks: usize) -> Vec<u32> {
    let bits = usize::BITS - (blocks - 1).leading_zeros();
    (0..1usize << bits)
        .map(|i| i.reverse_bits() >> (usize::BITS - bits))
        .filter(|&b| b < blocks)
        .map(|b| b as u32)
        .collect()
}

/// The points in the even order. A cloud no bigger than [`SPREAD_ABOVE`] is always drawn whole, so
/// its order is left as it is.
pub(crate) fn spread(points: Vec<Point>) -> Vec<Point> {
    let n = points.len();
    let blocks = n / BLOCK;
    if n <= SPREAD_ABOVE || blocks < 3 {
        return points;
    }
    let order = block_order(blocks);
    // One parallel pass writes the output in place; the short block at the end stays at the end.
    (0..n)
        .into_par_iter()
        .with_min_len(1 << 14)
        .map(|i| {
            let j = i / BLOCK;
            let from = if j < blocks {
                order[j] as usize * BLOCK
            } else {
                j * BLOCK
            };
            points[from + i % BLOCK]
        })
        .collect()
}
