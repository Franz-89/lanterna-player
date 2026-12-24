//! The curves of the interface's animations. macOS keeps its own copy (`theme/Motion.swift`): it asks for one on every
//! frame.

/// Cubic ease-out: fast start, gentle stop.
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Ease-out with a short, damped return. The input is already eased. Only for movement: opacity must not go back.
pub fn settle(progress: f32) -> f32 {
    let p = progress.clamp(0.0, 1.0);
    p + 1.55 * p.powi(3) * (1.0 - p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curves_start_at_zero_and_end_at_one() {
        for curve in [ease_out_cubic, settle] {
            assert_eq!(curve(0.0), 0.0);
            assert_eq!(curve(1.0), 1.0);
            assert_eq!(curve(-3.0), 0.0);
            assert_eq!(curve(9.0), 1.0);
        }
        assert!(ease_out_cubic(0.5) > 0.5, "fast at the start");
        assert!(settle(0.95) > 1.0, "goes past the end, then back");
    }
}
