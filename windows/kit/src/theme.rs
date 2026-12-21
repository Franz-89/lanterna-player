//! Every colour, size, duration and font of the interface, in one place.
//! Sizes are device-independent pixels (1 dip = 1/96 inch) unless stated otherwise.
//!
//! The values that are the same in the Windows, Linux and macOS apps are generated from
//! `shared/theme/theme.toml` by `build.rs` and included below under the names they always had. What stays
//! here exists only on Windows (and Linux), or has another value on the Mac.

pub mod notice;

use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
        Color { r, g, b, a }
    }
    pub const fn white(a: f32) -> Color {
        Color::rgba(1.0, 1.0, 1.0, a)
    }
    pub const fn black(a: f32) -> Color {
        Color::rgba(0.0, 0.0, 0.0, a)
    }
    pub const fn with_alpha(self, a: f32) -> Color {
        Color { a, ..self }
    }
    /// Scales the alpha (used for disabled and animated states).
    pub fn faded(self, k: f32) -> Color {
        Color {
            a: self.a * k,
            ..self
        }
    }
}

// The shared colours, sizes and durations (`shared/theme/theme.toml`).
include!(concat!(env!("OUT_DIR"), "/theme.rs"));

#[cfg(test)]
#[path = "../../../shared/build/theme_pins.rs"]
mod shared_values;

// ---- colours
/// The dark mark of the warning icon: the shared `INK`.
pub const NOTICE_WARNING_MARK: Color = INK;

// ---- bottom bar
// Not in the Mac theme (it has no such constant).
/// Space kept between subtitles and the top edge of the bar while it is shown.
pub const SUBTITLE_BAR_GAP: f32 = 8.0;
/// Minimum width of the flexible seek bar in the single-row control bar.
pub const SEEK_MIN_W: f32 = 96.0;
/// Minimum full-bar width (fits Play, Mute, expanded Volume, min Seek, CC, Gear and Fullscreen).
pub const BAR_FULL_MIN_W: f32 = 424.0;
/// Compact audio window widths, including the cover beside the single-row bar.
pub const AUDIO_WINDOW_DEFAULT_W: u32 = 660;
pub const AUDIO_WINDOW_MIN_W: u32 = 432;

// ---- OSD, glyph, tooltip, empty state
pub const OSD_W: f32 = 760.0;
// Windows and Mac (`Theme.osdTopBelowTitle`, same 54) only: the Linux theme has no such constant.
pub const OSD_BELOW_TITLE_TOP: f32 = 54.0;

// ---- 360 orientation sphere
// Windows and Linux only: the Mac keeps these two numbers in `OrientGeometry` (view360/View360.swift).
pub const ORIENT_SIZE: f32 = 64.0;
pub const ORIENT_MARGIN: f32 = 16.0;

// ---- settings panel
// Differs on the Mac: `Theme.chevronSize` is 12 there (an SF Symbol, not the Segoe glyph).
pub const CHEVRON_SIZE: f32 = 13.0;

// ---- timing
// Windows only: not in the Linux or Mac theme.
pub const OSD_HOLD_UPDATE: Duration = Duration::from_millis(4000);
// Windows and Linux only: the Mac theme has no such constant.
/// Animated return of a 360 view to its initial direction.
pub const VIEW_RESET_ANIM: Duration = Duration::from_millis(250);

// ---- fonts (first available family wins)
// Windows and Linux only: the Mac uses the system font and SF Symbols (`FONT_COMPASS` is a literal 11 in `Theme.compassFont`).
pub const UI_FONTS: &[&str] = &["Segoe UI Variable Text", "Segoe UI Variable", "Segoe UI"];
pub const FONT_COMPASS: f32 = 11.0;
