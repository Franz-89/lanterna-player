//! The small rules of viewing a picture that every app follows alike: how far a key or the wheel
//! zooms, what the zoom message says, what "actual size" asks of the view and where a quarter
//! turn leads. The zoom limits, the fit and the pan live in [`super::view`]; these are the steps
//! the apps take on top of them.

use super::view::ImageViewState;

/// The zoom of one press of Plus or Minus.
pub const KEY_ZOOM_FACTOR: f64 = 1.25;
/// The zoom of one wheel notch.
pub const WHEEL_ZOOM_FACTOR: f64 = 1.2;
/// How close to 1:1 a zoom must be to count as actual size already.
pub const ACTUAL_SIZE_TOLERANCE: f64 = 0.005;

/// The zoom factor of `steps` presses of a zoom key (negative: Minus).
pub fn key_zoom_factor(steps: i32) -> f64 {
    KEY_ZOOM_FACTOR.powi(steps)
}

/// The zoom factor of a wheel turn of `notches` upwards (negative: downwards). Devices that report
/// fractions of a notch zoom in proportion.
pub fn wheel_zoom_factor(notches: f64) -> f64 {
    WHEEL_ZOOM_FACTOR.powf(notches)
}

/// The zoom as the percentage the message shows (at least 1), or `None` while the picture fits.
pub fn zoom_percent(fit: bool, scale: f64) -> Option<u32> {
    (!fit).then(|| (scale * 100.0).round().max(1.0) as u32)
}

/// The rotation after `steps` quarter turns clockwise (negative: counterclockwise) from `current`.
pub fn rotation_after(current: u32, steps: i32) -> u32 {
    (i64::from(current) + i64::from(steps) * 90).rem_euclid(360) as u32
}

/// What choosing "actual size" from a menu asks of the view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ActualSizeStep {
    /// The picture fits: the view's own Fit/actual-size toggle goes to 1:1.
    Toggle,
    /// Zoomed: multiply the zoom by this factor to reach 1:1.
    Zoom(f64),
    /// Already at actual size.
    Keep,
}

/// How to reach actual size (1:1) from `state`, whatever the zoom is now.
pub fn actual_size_step(state: ImageViewState) -> ActualSizeStep {
    if state.fit {
        ActualSizeStep::Toggle
    } else if (state.scale - 1.0).abs() > ACTUAL_SIZE_TOLERANCE {
        ActualSizeStep::Zoom(1.0 / state.scale)
    } else {
        ActualSizeStep::Keep
    }
}

#[cfg(test)]
mod tests;
