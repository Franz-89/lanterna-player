//! Pictures: the zoom, the drag that moves an enlarged picture, the slideshow and the turning of
//! the picture. The rules of zoom, fit and timing live in the core; this is the part that turns
//! gestures and keys into calls to it and shows what it answers (mirrors
//! `windows/src/image_mode`).

pub(crate) mod ui;

#[cfg(test)]
mod tests;

/// The zoom of one press of Plus or Minus.
pub const KEY_ZOOM_FACTOR: f64 = 1.25;
/// The zoom of one wheel notch.
pub const WHEEL_ZOOM_FACTOR: f64 = 1.2;

/// The zoom factor of a scroll of `notches` upwards (negative: downwards). Devices that report
/// fractions of a notch zoom in proportion.
pub fn wheel_zoom_factor(notches: f64) -> f64 {
    WHEEL_ZOOM_FACTOR.powf(notches)
}

/// Whether a newly loaded file sizes the window. Going from one picture to the next keeps the
/// window, so the picture takes its place; every other load follows the window-size setting.
pub const fn fits_window(entering_image: bool, was_image: bool) -> bool {
    !(entering_image && was_image)
}

/// The rotation after `steps` quarter turns clockwise (negative: counterclockwise) from `current`.
pub fn rotation_after(current: u32, steps: i32) -> u32 {
    (i64::from(current) + i64::from(steps) * 90).rem_euclid(360) as u32
}

/// The zoom of the picture as the percentage the message shows, or `None` while it fits.
pub fn zoom_percent(fit: bool, scale: f64) -> Option<u32> {
    (!fit).then(|| (scale * 100.0).round().max(1.0) as u32)
}
