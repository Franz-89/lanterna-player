//! When a drawing shown larger than its pixels is drawn again with more of them.

/// Longest side of a sharper rendering.
pub(crate) const MAX_SIDE: u32 = 16_384;
/// Most pixels of a sharper rendering.
pub(crate) const MAX_PIXELS: f64 = 120_000_000.0;

/// Long side of the next rendering of a drawing now shown as `width` x `height` pixels, when the
/// picture covers `wanted_long` screen pixels on its long side: the current long side doubled as
/// many times as it takes to give every screen pixel a pixel of its own, within [`MAX_SIDE`] and
/// [`MAX_PIXELS`]. `None` when the rendering has enough pixels or cannot grow.
pub(crate) fn next_long_side(width: u32, height: u32, wanted_long: f64) -> Option<u32> {
    let long = width.max(height);
    if long == 0 || !wanted_long.is_finite() {
        return None;
    }
    let (w, h) = (f64::from(width), f64::from(height));
    let mut side = long;
    while f64::from(side) < wanted_long {
        let Some(next) = side.checked_mul(2) else {
            break;
        };
        let k = f64::from(next) / f64::from(long);
        if next > MAX_SIDE || (w * k).round() * (h * k).round() > MAX_PIXELS {
            break;
        }
        side = next;
    }
    (side > long).then_some(side)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubles_until_every_screen_pixel_has_one() {
        assert_eq!(next_long_side(4096, 2048, 4096.0), None);
        assert_eq!(next_long_side(4096, 2048, 4097.0), Some(8192));
        assert_eq!(next_long_side(4096, 2048, 8192.0), Some(8192));
        assert_eq!(next_long_side(4096, 2048, 8193.0), Some(8192));
        assert_eq!(next_long_side(4096, 1024, 9000.0), Some(16_384));
        assert_eq!(next_long_side(6000, 3000, 7000.0), Some(12_000));
    }

    #[test]
    fn never_asks_for_a_smaller_picture_or_a_bad_number() {
        assert_eq!(next_long_side(8192, 8192, 100.0), None);
        assert_eq!(next_long_side(8192, 8192, f64::NAN), None);
        assert_eq!(next_long_side(0, 0, 100.0), None);
    }

    #[test]
    fn stops_at_the_side_and_pixel_limits() {
        // 16384 x 16384 is 268 million pixels: a square stops at 8192.
        assert_eq!(next_long_side(4096, 4096, 1e9), Some(8192));
        // 16384 x 8192 is 134 million pixels: a 2:1 drawing stops at 8192 too.
        assert_eq!(next_long_side(4096, 2048, 1e9), Some(8192));
        // A wide drawing keeps its pixels in the long side: up to 16384.
        assert_eq!(next_long_side(4096, 256, 1e9), Some(16_384));
        assert_eq!(next_long_side(16_384, 1024, 1e9), None);
        // The limit is on the doubled picture, not on the wish.
        assert_eq!(next_long_side(8192, 8192, 1e9), None);
    }
}
