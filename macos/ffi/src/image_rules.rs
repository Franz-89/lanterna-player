//! The small rules of viewing a picture, so the Mac app zooms, words and turns as the other apps do.

use lanterna_core::image as core;

use crate::media::ImageViewState;

/// What choosing "actual size" from a menu asks of the view.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum ActualSizeStep {
    /// The picture fits: the view's own Fit/actual-size toggle goes to 1:1.
    Toggle,
    /// Zoomed: multiply the zoom by `factor` to reach 1:1.
    Zoom { factor: f64 },
    /// Already at actual size.
    Keep,
}

/// The zoom factor of `steps` presses of a zoom key (negative: zoom out).
#[uniffi::export]
pub fn image_key_zoom_factor(steps: i32) -> f64 {
    core::key_zoom_factor(steps)
}

/// The zoom factor of a wheel turn of `notches` (positive zooms in); fractions of a notch zoom in proportion.
#[uniffi::export]
pub fn image_wheel_zoom_factor(notches: f64) -> f64 {
    core::wheel_zoom_factor(notches)
}

/// The zoom as the percentage its message shows (at least 1), or `None` while the picture fits.
#[uniffi::export]
pub fn image_zoom_percent(fit: bool, scale: f64) -> Option<u32> {
    core::zoom_percent(fit, scale)
}

/// The rotation after `steps` quarter turns clockwise (negative: counterclockwise) from `current` degrees.
#[uniffi::export]
pub fn image_rotation_after(current: u32, steps: i32) -> u32 {
    core::rotation_after(current, steps)
}

/// How to reach actual size (1:1) from `state`.
#[uniffi::export]
pub fn image_actual_size_step(state: ImageViewState) -> ActualSizeStep {
    match core::actual_size_step(lanterna_core::ImageViewState {
        scale: state.scale,
        fit: state.fit,
        pannable: state.pannable,
    }) {
        core::ActualSizeStep::Toggle => ActualSizeStep::Toggle,
        core::ActualSizeStep::Zoom(factor) => ActualSizeStep::Zoom { factor },
        core::ActualSizeStep::Keep => ActualSizeStep::Keep,
    }
}

#[cfg(test)]
mod tests;
