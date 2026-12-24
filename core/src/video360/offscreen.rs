//! The offscreen picture of a host that projects 360 video itself (the render API).

/// The size of a texture for a picture of `size` pixels: its own size, shrunk in proportion when a side is
/// longer than `limit`. Never 0.
pub fn texture_size(size: (u32, u32), limit: u32) -> (u32, u32) {
    let (w, h) = (size.0.max(1), size.1.max(1));
    let limit = limit.max(1);
    let longest = w.max(h);
    if longest <= limit {
        return (w, h);
    }
    let shrunk = |side: u32| {
        let side = f64::from(side) * f64::from(limit) / f64::from(longest);
        (side.round() as u32).max(1)
    };
    (shrunk(w), shrunk(h))
}

#[cfg(test)]
mod tests {
    use super::texture_size;

    #[test]
    fn a_picture_larger_than_the_limit_keeps_its_shape() {
        assert_eq!(texture_size((8192, 1344), 8192), (8192, 1344));
        assert_eq!(texture_size((8192, 1344), 4096), (4096, 672));
        assert_eq!(texture_size((1080, 7680), 3840), (540, 3840));
        assert_eq!(texture_size((0, 0), 4096), (1, 1));
        assert_eq!(texture_size((40000, 1), 4096), (4096, 1));
    }
}
