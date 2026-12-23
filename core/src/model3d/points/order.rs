//! The order points are stored in: any prefix of the stored points is an even sample of the cloud.
//!
//! A scan is written in the order it was taken, so its first million points are one slab of the
//! scene. Blocks of 64 consecutive points are dealt out with a golden-ratio stride (block `j` of the
//! output is block `j * step mod blocks` of the input, `step` coprime with the number of blocks),
//! which spreads any run of output blocks evenly over the input. The permutation is a bijection, so
//! nothing is lost, it is the same for any thread count, and a block is still read in one go.

use rayon::prelude::*;

use super::{Point, SPREAD_ABOVE};

/// Points that stay together.
const BLOCK: usize = 64;

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// The stride for `blocks` blocks: the one nearest `blocks / phi` that is coprime with `blocks`.
fn step(blocks: usize) -> usize {
    let target = (blocks as f64 * 0.618_033_988_749_894_9) as usize;
    (0..blocks)
        .flat_map(|d| [target + d, target.saturating_sub(d)])
        .find(|&s| s >= 1 && s < blocks && gcd(s, blocks) == 1)
        .unwrap_or(1)
}

/// The points in the even order. A cloud no bigger than [`SPREAD_ABOVE`] is always drawn whole, so
/// its order is left as it is.
pub(crate) fn spread(points: Vec<Point>) -> Vec<Point> {
    let n = points.len();
    let blocks = n / BLOCK;
    if n <= SPREAD_ABOVE || blocks < 3 {
        return points;
    }
    let step = step(blocks);
    let mut out = vec![points[0]; n];
    out.par_chunks_mut(BLOCK)
        .enumerate()
        .for_each(|(j, block)| {
            // The short block at the end stays at the end.
            let from = if j < blocks {
                j * step % blocks * BLOCK
            } else {
                j * BLOCK
            };
            block.copy_from_slice(&points[from..from + block.len()]);
        });
    out
}
