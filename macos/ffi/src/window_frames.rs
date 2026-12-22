//! Window and Picture-in-Picture sizes and frames for the Mac app, computed by the shared rules in
//! `core::common::window_geometry`. The app only measures (screen areas, video size, chrome) and applies
//! the answer to the `NSWindow`.
//!
//! Numbers are AppKit points and frames: the origin is the bottom left and `y` grows upwards. The core
//! rules work with `y` growing downwards, so the vertical axis is flipped once, here.

use lanterna_core::common::window_geometry as core;

use crate::settings::WindowSize;

/// A size in points.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct GeoSize {
    pub width: f64,
    pub height: f64,
}

/// A point in AppKit coordinates.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct GeoPoint {
    pub x: f64,
    pub y: f64,
}

/// A frame in AppKit coordinates: `(x, y)` is the bottom left corner.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct GeoFrame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl GeoSize {
    fn pair(self) -> (f64, f64) {
        (self.width, self.height)
    }
}

impl From<(f64, f64)> for GeoSize {
    fn from((width, height): (f64, f64)) -> Self {
        GeoSize { width, height }
    }
}

impl GeoFrame {
    /// The same area as a core rectangle, with `y` growing downwards.
    fn rect(self) -> core::Rect {
        core::Rect::new(
            self.x,
            -(self.y + self.height),
            self.x + self.width,
            -self.y,
        )
    }

    fn placed(self) -> core::Placed {
        core::Placed {
            origin: (self.x, -(self.y + self.height)),
            size: (self.width, self.height),
        }
    }

    fn from_placed(p: &core::Placed) -> GeoFrame {
        GeoFrame {
            x: p.origin.0,
            y: -(p.origin.1 + p.size.1),
            width: p.size.0,
            height: p.size.1,
        }
    }
}

/// Video pixels per screen pixel of a "Window size" choice (half, original, double); `None` for the custom
/// choice, which leaves the window alone.
#[uniffi::export]
pub fn window_scale(mode: WindowSize) -> Option<f64> {
    core::physical_scale(mode.into())
}

/// Content size in points that shows `video` (pixels) at `scale` video pixels per screen pixel on a screen
/// with `backing` pixels per point (2 on Retina). Never above `available`, never below `minimum`; the
/// available area wins when the minimum does not fit.
#[uniffi::export]
pub fn window_content_size(
    video: GeoSize,
    scale: f64,
    backing: f64,
    available: GeoSize,
    minimum: GeoSize,
) -> GeoSize {
    core::scaled_size(
        video.pair(),
        scale / backing.max(1.0),
        available.pair(),
        minimum.pair(),
        core::DeviceSnap::None,
    )
    .into()
}

/// The bottom left corner of a window of size `outer` around `center`, moved back inside `work` when it
/// would leave it.
#[uniffi::export]
pub fn window_origin_around(center: GeoPoint, outer: GeoSize, work: GeoFrame) -> GeoPoint {
    let (x, y_down) = core::place_around_center(
        (center.x, -center.y),
        outer.pair(),
        &work.rect(),
        core::WholePixels::Round,
    );
    GeoPoint {
        x,
        y: -(y_down + outer.height),
    }
}

/// The largest size of the video's shape that fits `fraction` of `area` in both directions. With `enlarge`
/// false a video that is smaller already keeps its size.
#[uniffi::export]
pub fn fit_in_fraction(video: GeoSize, area: GeoSize, fraction: f64, enlarge: bool) -> GeoSize {
    core::fit_fraction_exact(video.pair(), area.pair(), fraction, enlarge).into()
}

/// Size of the Picture-in-Picture window `width` wide for a video of `aspect`: at least `min_width` wide,
/// at most `max_height` tall (the width shrinks then).
#[uniffi::export]
pub fn pip_window_size(
    width: f64,
    aspect: f64,
    min_width: f64,
    max_height: Option<f64>,
) -> GeoSize {
    core::pip_size_exact(width, aspect, min_width, max_height).into()
}

/// The Picture-in-Picture window on its first opening: `width` wide (as far as `visible` allows), at most
/// 80 % of the screen's height, its bottom right corner `margin` inside that of `visible`.
#[uniffi::export]
pub fn pip_corner_frame(
    visible: GeoFrame,
    aspect: f64,
    width: f64,
    margin: f64,
    min_width: f64,
) -> GeoFrame {
    GeoFrame::from_placed(&core::pip_corner_frame(
        &visible.rect(),
        aspect,
        width,
        margin,
        min_width,
    ))
}

/// The Picture-in-Picture window after the video's shape changed: same width, bottom right corner kept,
/// moved back inside `visible` when it would leave it.
#[uniffi::export]
pub fn pip_refit_frame(
    frame: GeoFrame,
    aspect: f64,
    visible: GeoFrame,
    min_width: f64,
) -> GeoFrame {
    GeoFrame::from_placed(&core::pip_refit_frame(
        &frame.placed(),
        aspect,
        &visible.rect(),
        min_width,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(x: f64, y: f64, width: f64, height: f64) -> GeoFrame {
        GeoFrame {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn a_window_is_placed_around_its_centre_and_kept_on_the_screen() {
        let work = frame(0.0, 25.0, 1440.0, 850.0);
        let outer = GeoSize {
            width: 800.0,
            height: 600.0,
        };
        let at = |x, y| window_origin_around(GeoPoint { x, y }, outer, work);
        assert_eq!(at(720.0, 450.0), GeoPoint { x: 320.0, y: 150.0 });
        // Pushed back inside at the right and at the bottom (AppKit: the bottom is the small y).
        assert_eq!(at(1400.0, 100.0), GeoPoint { x: 640.0, y: 25.0 });
        assert_eq!(at(0.0, 1000.0), GeoPoint { x: 0.0, y: 275.0 });
    }

    #[test]
    fn the_first_pip_frame_sits_in_the_bottom_right_corner_of_the_visible_area() {
        let visible = frame(0.0, 70.0, 1440.0, 805.0);
        let f = pip_corner_frame(visible, 16.0 / 9.0, 400.0, 16.0, 240.0);
        assert_eq!(f, frame(1024.0, 86.0, 400.0, 225.0));
    }

    #[test]
    fn a_tall_pip_window_is_capped_at_eighty_percent_of_the_screen() {
        let visible = frame(0.0, 0.0, 1440.0, 875.0);
        let f = pip_corner_frame(visible, 9.0 / 16.0, 400.0, 16.0, 240.0);
        assert_eq!(f.height, 700.0);
        assert_eq!(f.width, 394.0);
    }

    #[test]
    fn the_refit_keeps_the_width_and_the_bottom_right_corner() {
        let visible = frame(0.0, 0.0, 1920.0, 1040.0);
        let f = pip_refit_frame(frame(1504.0, 16.0, 400.0, 225.0), 4.0 / 3.0, visible, 240.0);
        assert_eq!(f, frame(1504.0, 16.0, 400.0, 300.0));
    }
}

