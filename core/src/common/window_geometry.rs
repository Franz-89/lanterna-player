//! Window geometry rules shared by the apps: how big the window is for a video, where it sits,
//! how big the Picture-in-Picture window is, and which saved geometry is used again.
//!
//! Everything here is pure arithmetic on numbers the apps measure (work areas, video sizes). Each
//! app keeps its own units (Windows: device pixels, Linux: logical pixels, macOS: points), its
//! coordinate orientation and its native placement calls. Where the apps round or limit in
//! different ways, the rule takes a parameter ([`DeviceSnap`], [`WholePixels`], [`Precision`],
//! [`AspectRule`], [`RestorePolicy`], [`RememberPolicy`]) instead of picking one behaviour.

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

/// How the video aspect (width / height) is made usable before it sizes the compact window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AspectRule {
    /// At least this value; NaN counts as it (Windows: 0.1).
    Floor(f64),
    /// Between the two bounds (Linux: 0.25 to 4).
    Clamp(f64, f64),
    /// Not finite or not above `min`: use `fallback` (macOS: 0.1 and 16:9).
    FallbackBelow { min: f64, fallback: f64 },
}

impl AspectRule {
    fn apply(self, aspect: f64) -> f64 {
        match self {
            AspectRule::Floor(floor) => {
                if aspect.is_nan() {
                    floor
                } else {
                    aspect.max(floor)
                }
            }
            AspectRule::Clamp(lo, hi) => aspect.clamp(lo, hi),
            AspectRule::FallbackBelow { min, fallback } => {
                if aspect.is_finite() && aspect > min {
                    aspect
                } else {
                    fallback
                }
            }
        }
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

/// Limits of the compact window; each app passes its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PipLimits {
    pub aspect: AspectRule,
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
    let aspect = limits.aspect.apply(aspect);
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

// ---------------------------------------------------------------------------------------------
// Remembered geometry
// ---------------------------------------------------------------------------------------------

/// How much of a saved window must be on a screen for it to be used again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    /// Not checked (Linux: the compositor places the window).
    Ignored,
    /// The window touches any screen (Windows).
    Touches,
    /// At least half of its area is on one screen (macOS).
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
    let seen = |need_half: bool| {
        let area = frame.width() * frame.height();
        screens.iter().any(|s| {
            let overlap = frame.overlap_area(s);
            if need_half {
                overlap * 2.0 >= area
            } else {
                overlap > 0.0
            }
        })
    };
    let visible = match policy.visibility {
        Visibility::Ignored => true,
        Visibility::Touches => seen(false),
        Visibility::HalfOnOneScreen => seen(true),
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

/// Which mode wins when several are active, and what happens when the winner has nothing to give.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RememberPolicy {
    /// Modes in the order they are consulted.
    pub priority: &'static [WindowMode],
    /// When Audio is active but no video window came before it: remember nothing (the saved geometry
    /// stays) instead of the current window.
    pub audio_without_video_saves_nothing: bool,
}

/// The geometry to save when the app closes: the normal video window as it was before the first active
/// mode of `policy.priority` that knows it, otherwise `current` (the window as it is now).
pub fn remember_geometry(
    active: &[ModeMemory],
    current: Option<WindowGeometry>,
    policy: &RememberPolicy,
) -> Option<WindowGeometry> {
    for mode in policy.priority {
        let Some(memory) = active.iter().find(|m| m.mode == *mode) else {
            continue;
        };
        if let Some(before) = memory.before {
            return Some(before);
        }
        if *mode == WindowMode::Audio && policy.audio_without_video_saves_nothing {
            return None;
        }
    }
    current
}

#[cfg(test)]
mod tests;
