//! Window geometry rules shared by the apps: how big the window is for a video, where it sits,
//! how big the Picture-in-Picture window is, and which saved geometry is used again.
//!
//! Everything here is pure arithmetic on numbers the apps measure (work areas, video sizes). Each
//! app keeps its own units (Windows: device pixels, Linux: logical pixels, macOS: points), its
//! coordinate orientation and its native placement calls. Where the apps round or limit in
//! different ways, the rule takes a parameter ([`DeviceSnap`], [`WholePixels`], [`Precision`],
//! [`RestorePolicy`]) instead of picking one behaviour.

use crate::settings::WindowGeometry;

/// A rectangle by its edges (`right` and `bottom` are exclusive). The apps pass the orientation
/// they use; the rules below treat `top` as the smaller `y`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Rect {
    pub fn new(left: f64, top: f64, right: f64, bottom: f64) -> Self {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(&self) -> f64 {
        self.right - self.left
    }

    pub fn height(&self) -> f64 {
        self.bottom - self.top
    }

    /// Area shared with `other` (0 when they do not overlap).
    pub fn overlap_area(&self, other: &Rect) -> f64 {
        let w = self.right.min(other.right) - self.left.max(other.left);
        let h = self.bottom.min(other.bottom) - self.top.max(other.top);
        if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
    }
}

// ---------------------------------------------------------------------------------------------
// Window size for a video
// ---------------------------------------------------------------------------------------------

/// Physical scale of a "Window size" choice (video pixels per screen pixel): Half 0.5, Original 1,
/// Double 2; `None` for Custom, which leaves the window as the user left it.
pub fn physical_scale(mode: crate::settings::WindowSize) -> Option<f64> {
    use crate::settings::WindowSize::*;
    match mode {
        Half => Some(0.5),
        Original => Some(1.0),
        Double => Some(2.0),
        Custom => None,
    }
}

/// Size that shows a video of `video` pixels at `fraction` of the `available` size, keeping its
/// aspect ratio, raised to `min` on the limiting side and capped by `available`. Single precision
/// and whole pixels, as Windows and Linux have always computed it.
pub fn fit_fraction_size(
    video: (u32, u32),
    available: (i32, i32),
    fraction: f32,
    min: (i32, i32),
) -> (i32, i32) {
    let (vw, vh) = (video.0.max(1) as f32, video.1.max(1) as f32);
    let k = ((available.0 as f32 * fraction) / vw).min((available.1 as f32 * fraction) / vh);
    let mut w = (vw * k).round() as i32;
    let mut h = (vh * k).round() as i32;
    // Very small windows: raise to the minimum on the limiting side while keeping the aspect.
    if w < min.0 || h < min.1 {
        let up = (min.0 as f32 / vw).max(min.1 as f32 / vh);
        w = (vw * up).round() as i32;
        h = (vh * up).round() as i32;
    }
    (w.min(available.0.max(1)), h.min(available.1.max(1)))
}

/// Size that shows `video` at the largest scale that fits `fraction` of `area` in both directions,
/// keeping the aspect ratio, in whole units and double precision (macOS points, which may be
/// fractional). With `enlarge` false the video is only shrunk, never scaled above its own size.
pub fn fit_fraction_exact(
    video: (f64, f64),
    area: (f64, f64),
    fraction: f64,
    enlarge: bool,
) -> (f64, f64) {
    let top = if enlarge { f64::INFINITY } else { 1.0 };
    scaled_size(
        video,
        top,
        (area.0 * fraction, area.1 * fraction),
        (0.0, 0.0),
        DeviceSnap::None,
    )
}

/// Whether a scaled size is snapped to whole device pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DeviceSnap {
    /// The size is rounded to the nearest whole unit (Windows works in device pixels; macOS in points).
    None,
    /// The size is a whole number of logical pixels whose device size (`size * scale`, rounded) is
    /// nearest to the exact one: on a 150 % screen 1067 logical would give 1601 device pixels for a
    /// 1600 px video, so 1066 is taken instead. Linux, with fractional scale factors. The value is the
    /// screen's scale factor and must be finite and positive.
    Device(f64),
}

/// The whole logical size whose buffer (`size * device_scale`, rounded) is nearest to the `exact`
/// logical size's.
pub fn snap_to_device(exact: f64, device_scale: f64) -> f64 {
    let wanted = (exact * device_scale).round();
    let low = (wanted / device_scale).floor();
    let miss = |logical: f64| ((logical * device_scale).round() - wanted).abs();
    if miss(low + 1.0) < miss(low) {
        low + 1.0
    } else {
        low
    }
}

/// Size that shows `video` at `scale` (video units per size unit), never above `available` and
/// never below `minimum`, keeping the aspect ratio. The area takes precedence if the minimum cannot
/// fit at the video's aspect ratio. Sizes are whole numbers (as `f64`).
pub fn scaled_size(
    video: (f64, f64),
    scale: f64,
    available: (f64, f64),
    minimum: (f64, f64),
    snap: DeviceSnap,
) -> (f64, f64) {
    let (vw, vh) = (video.0.max(1.0), video.1.max(1.0));
    let (aw, ah) = (available.0.max(0.0), available.1.max(0.0));
    let lowest = (minimum.0 / vw).max(minimum.1 / vh);
    let highest = (aw / vw).min(ah / vh);
    let limited = scale.max(lowest).min(highest);
    match snap {
        DeviceSnap::Device(device_scale) if (limited - scale).abs() <= f64::EPSILON => (
            snap_to_device(vw * limited, device_scale).min(aw.max(1.0)),
            snap_to_device(vh * limited, device_scale).min(ah.max(1.0)),
        ),
        // Held by the minimum or the area (or no snapping): the nearest whole size.
        _ => ((vw * limited).round(), (vh * limited).round()),
    }
}

/// How halves of a size are treated when placing a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WholePixels {
    /// Integer pixels: `outer / 2` truncates toward zero (Windows).
    Truncate,
    /// Fractional units: halves are exact and the resulting origin is rounded (macOS points).
    Round,
}

/// Origin of a window of size `outer` centred in `work`.
pub fn centered_origin(work: &Rect, outer: (f64, f64), whole: WholePixels) -> (f64, f64) {
    let half = |free: f64| match whole {
        WholePixels::Truncate => (free / 2.0).trunc(),
        WholePixels::Round => free / 2.0,
    };
    let (x, y) = (
        work.left + half(work.width() - outer.0),
        work.top + half(work.height() - outer.1),
    );
    match whole {
        WholePixels::Truncate => (x, y),
        WholePixels::Round => (x.round(), y.round()),
    }
}

/// Origin of a window of size `outer` around `center`, moved back inside `work` if it would leave it
/// (a window larger than the area sticks to the top left).
pub fn place_around_center(
    center: (f64, f64),
    outer: (f64, f64),
    work: &Rect,
    whole: WholePixels,
) -> (f64, f64) {
    let half = |v: f64| match whole {
        WholePixels::Truncate => (v / 2.0).trunc(),
        WholePixels::Round => v / 2.0,
    };
    let x = (center.0 - half(outer.0)).clamp(work.left, (work.right - outer.0).max(work.left));
    let y = (center.1 - half(outer.1)).clamp(work.top, (work.bottom - outer.1).max(work.top));
    match whole {
        WholePixels::Truncate => (x, y),
        WholePixels::Round => (x.round(), y.round()),
    }
}

// ---------------------------------------------------------------------------------------------
// Picture-in-Picture
// ---------------------------------------------------------------------------------------------

/// Narrowest and widest video shape the compact window follows (width / height).
const PIP_ASPECT_MIN: f64 = 0.25;
const PIP_ASPECT_MAX: f64 = 4.0;

/// The video aspect (width / height) as it sizes the compact window, the same on every platform: a
/// value that is not finite or not above zero (no picture yet, a 360 video) gives 16:9, any other is
/// kept between 1:4 and 4:1 so the window never becomes a sliver.
pub fn pip_aspect(aspect: f64) -> f64 {
    if aspect.is_finite() && aspect > 0.0 {
        aspect.clamp(PIP_ASPECT_MIN, PIP_ASPECT_MAX)
    } else {
        16.0 / 9.0
    }
}

/// Floating-point width of the width / aspect division, so that every app keeps its rounding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Precision {
    /// Single precision (Windows and Linux).
    F32,
    /// Double precision (macOS).
    F64,
}

impl Precision {
    fn divide_round(self, a: f64, b: f64) -> f64 {
        match self {
            Precision::F32 => ((a as f32) / (b as f32)).round() as f64,
            Precision::F64 => (a / b).round(),
        }
    }

    fn multiply_round(self, a: f64, b: f64) -> f64 {
        match self {
            Precision::F32 => ((a as f32) * (b as f32)).round() as f64,
            Precision::F64 => (a * b).round(),
        }
    }
}

/// Limits of the compact window; each app passes its own (the aspect rule is shared, see [`pip_aspect`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PipLimits {
    pub precision: Precision,
    /// The width never goes below this (0 for none).
    pub min_width: f64,
    /// The height never goes below this.
    pub min_height: f64,
    /// The height never goes above this: the width shrinks instead, down to `min_width`.
    pub max_height: Option<f64>,
}

/// Size `(width, height)` of the compact window for a video of `aspect`, `width` wide.
pub fn pip_size(width: f64, aspect: f64, limits: &PipLimits) -> (f64, f64) {
    let aspect = pip_aspect(aspect);
    let mut w = width.max(limits.min_width);
    let mut h = limits.precision.divide_round(w, aspect);
    if let Some(max_h) = limits.max_height
        && h > max_h
    {
        w = limits
            .precision
            .multiply_round(max_h, aspect)
            .max(limits.min_width);
        h = limits.precision.divide_round(w, aspect);
    }
    (w, h.max(limits.min_height))
}

/// Top left corner of a window of `size` whose bottom right corner sits `margin` inside the bottom
/// right corner of `work` (y grows downwards). With `margin` 0 and `work` the window's own frame it
/// keeps the corner while the size changes.
pub fn bottom_right_origin(work: &Rect, size: (f64, f64), margin: f64) -> (f64, f64) {
    (work.right - margin - size.0, work.bottom - margin - size.1)
}

/// The compact window is never taller than this share of the screen's height.
pub const PIP_MAX_SCREEN_FRACTION: f64 = 0.8;

/// The tallest the compact window gets on a screen `screen_height` high.
pub fn pip_max_height(screen_height: f64) -> f64 {
    screen_height * PIP_MAX_SCREEN_FRACTION
}

/// A window frame as its top left corner (`y` grows downwards) and its size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub origin: (f64, f64),
    pub size: (f64, f64),
}

/// Frame of the compact window on its first opening: as wide as `width` allows (never wider than
/// `work` minus the margins, never below `min_width`), at most [`pip_max_height`] tall, with its
/// bottom right corner `margin` inside the corner of `work`. Whole units, doubles (macOS points).
pub fn pip_corner_frame(
    work: &Rect,
    aspect: f64,
    width: f64,
    margin: f64,
    min_width: f64,
) -> Placed {
    let width = width.min((work.width() - 2.0 * margin).max(min_width));
    let size = pip_size_exact(
        width,
        aspect,
        min_width,
        Some(pip_max_height(work.height())),
    );
    let origin = bottom_right_origin(work, size, margin);
    placed_inside(origin, size, work)
}

/// Frame of the compact window after the video's shape changed: the same width (at most the width
/// of `work`, at least `min_width`), the new height, the bottom right corner kept, then moved back
/// inside `work` when it would leave it.
pub fn pip_refit_frame(frame: &Placed, aspect: f64, work: &Rect, min_width: f64) -> Placed {
    let width = frame.size.0.min(work.width());
    let size = pip_size_exact(
        width,
        aspect,
        min_width,
        Some(pip_max_height(work.height())),
    );
    let right = frame.origin.0 + frame.size.0;
    let bottom = frame.origin.1 + frame.size.1;
    placed_inside((right - size.0, bottom - size.1), size, work)
}

/// [`pip_size`] in double precision, the form macOS uses (heights of at least 1).
pub fn pip_size_exact(
    width: f64,
    aspect: f64,
    min_width: f64,
    max_height: Option<f64>,
) -> (f64, f64) {
    let limits = PipLimits {
        precision: Precision::F64,
        min_width,
        min_height: 1.0,
        max_height,
    };
    pip_size(width, aspect, &limits)
}

/// The frame of `size` whose top left corner is `origin`, moved (never resized) back inside `work`.
fn placed_inside(origin: (f64, f64), size: (f64, f64), work: &Rect) -> Placed {
    let center = (origin.0 + size.0 / 2.0, origin.1 + size.1 / 2.0);
    Placed {
        origin: place_around_center(center, size, work, WholePixels::Round),
        size,
    }
}

// ---------------------------------------------------------------------------------------------
// Remembered geometry
// ---------------------------------------------------------------------------------------------

/// How much of a saved window must be on a screen for it to be used again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    /// Not checked (Linux: the compositor places the window).
    Ignored,
    /// At least half of its area is on one screen (macOS, Windows).
    HalfOnOneScreen,
}

/// Rules for reusing the geometry saved by the last run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestorePolicy {
    /// Smaller windows are ignored.
    pub min_size: (u32, u32),
    /// Larger windows are ignored (`None`: no limit).
    pub max_size: Option<(u32, u32)>,
    pub visibility: Visibility,
    /// The size is reduced to fit this one (Windows: the work area of the screen it was on), at least 1.
    pub fit_into: Option<(i32, i32)>,
}

/// The saved geometry as it should be reused, or `None` when it must be ignored (too small, too large,
/// not enough on any of `screens`). The position is returned unchanged.
pub fn restore_geometry(
    saved: &WindowGeometry,
    screens: &[Rect],
    policy: &RestorePolicy,
) -> Option<WindowGeometry> {
    if saved.width < policy.min_size.0 || saved.height < policy.min_size.1 {
        return None;
    }
    if let Some(max) = policy.max_size
        && (saved.width > max.0 || saved.height > max.1)
    {
        return None;
    }
    let frame = Rect::new(
        saved.x as f64,
        saved.y as f64,
        saved.x as f64 + saved.width as f64,
        saved.y as f64 + saved.height as f64,
    );
    let visible = match policy.visibility {
        Visibility::Ignored => true,
        Visibility::HalfOnOneScreen => {
            let area = frame.width() * frame.height();
            screens.iter().any(|s| frame.overlap_area(s) * 2.0 >= area)
        }
    };
    if !visible {
        return None;
    }
    let mut out = *saved;
    if let Some((fw, fh)) = policy.fit_into {
        out.width = (saved.width as i32).clamp(1, fw.max(1)) as u32;
        out.height = (saved.height as i32).clamp(1, fh.max(1)) as u32;
    }
    Some(out)
}

/// A temporary window mode that replaces the normal video window while it lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowMode {
    Fullscreen,
    Pip,
    Audio,
}

/// What the app can tell of a temporary mode that is active: the geometry of the normal video window
/// it replaced, if it knows one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModeMemory {
    pub mode: WindowMode,
    pub before: Option<WindowGeometry>,
}

/// The geometry to save when the app closes, the same rule on every platform. The normal video window
/// as it was before the first active mode that knows it, consulted in this order: the audio window,
/// Picture-in-Picture, full screen. When the audio window is active and no video window came before it,
/// nothing is saved (`None`: the saved geometry stays). Otherwise `current` (the window as it is now).
pub fn remember_geometry(
    active: &[ModeMemory],
    current: Option<WindowGeometry>,
) -> Option<WindowGeometry> {
    for mode in [WindowMode::Audio, WindowMode::Pip, WindowMode::Fullscreen] {
        let Some(memory) = active.iter().find(|m| m.mode == mode) else {
            continue;
        };
        if let Some(before) = memory.before {
            return Some(before);
        }
        if mode == WindowMode::Audio {
            return None;
        }
    }
    current
}

#[cfg(test)]
mod tests;
