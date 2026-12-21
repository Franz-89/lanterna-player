//! Every colour, size, duration and font of the interface, in one place.
//! Sizes are logical pixels (1 px = 1 dip on Windows), durations are the same as on Windows.
//!
//! The values that are the same in the Windows, Linux and macOS apps are generated from
//! `shared/theme/theme.toml` by `build.rs` and included below under the names they always had. What stays
//! here exists only on Linux (and Windows), or has another value on the Mac.
//!
//! Most of these are consumed by the overlay widgets of later steps.
#![allow(dead_code)]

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
#[path = "../../shared/build/theme_pins.rs"]
mod shared_values;

// ---- colours
/// The dark mark of the warning icon: the shared `INK`.
pub const NOTICE_WARNING_MARK: Color = INK;

// ---- bottom bar
// Windows and Linux only: not in the Mac theme.
/// Space kept between subtitles and the top edge of the bar while it is shown.
pub const SUBTITLE_BAR_GAP: f32 = 8.0;
/// Minimum width of the flexible seek bar in the single-row control bar.
pub const SEEK_MIN_W: f32 = 96.0;
/// Minimum full-bar width (fits Play, Mute, expanded Volume, min Seek, CC, Gear and Fullscreen).
pub const BAR_FULL_MIN_W: f32 = 424.0;
/// Compact audio window widths, including the cover beside the single-row bar.
pub const AUDIO_WINDOW_DEFAULT_W: u32 = 660;
pub const AUDIO_WINDOW_MIN_W: u32 = 432;

// ---- compact audio window (client area below the header bar, in logical pixels)
// Linux and Mac (`Theme.audioBarRadius`, same 12) only: Windows has no such constant.
/// Radius of the bar's glass in the compact audio window.
pub const AUDIO_BAR_RADIUS: f32 = 12.0;

// ---- OSD, glyph, tooltip, empty state
pub const OSD_W: f32 = 760.0;

// ---- 360 orientation sphere
// Windows and Linux only: the Mac keeps these two numbers in `OrientGeometry` (view360/View360.swift).
pub const ORIENT_SIZE: f32 = 64.0;
pub const ORIENT_MARGIN: f32 = 16.0;

// ---- settings panel
// Linux only: Windows and Mac have no such constant.
/// Space of the title of a group of settings (Playback, Audio, Subtitles, Window).
pub const SETTINGS_HEADING_H: f32 = 30.0;

// ---- window
// Linux only (GDK gives no work area).
/// Left out of the monitor when a window is sized to a video: GDK gives no work area, so room is
/// kept for a side dock, the top bar and the window frame.
pub const WORK_MARGIN_W: i32 = 96;
pub const WORK_MARGIN_H: i32 = 96;

// ---- timing
// Windows and Linux only: the Mac theme has no such constant.
/// Animated return of a 360 view to its initial direction.
pub const VIEW_RESET_ANIM: Duration = Duration::from_millis(250);
/// Linux only: the least time between two keyframe seeks while the seek bar is dragged.
pub const SCRUB_INTERVAL: Duration = Duration::from_millis(50);

// ---- fonts (first available family wins)
// Windows and Linux only: the Mac uses the system font and SF Symbols (`FONT_COMPASS` is a literal 11 in `Theme.compassFont`).
pub const UI_FONTS: &[&str] = &["Segoe UI Variable Text", "Segoe UI Variable", "Segoe UI"];
pub const ICON_FONTS: &[&str] = &["Segoe Fluent Icons", "Segoe MDL2 Assets"];
pub const FONT_COMPASS: f32 = 11.0;

/// Window and video surface background: black from the very first frame, so nothing flashes.
pub const WINDOW_BG: &str = "#000000";

/// Application stylesheet, loaded for the whole display before the first window exists.
pub fn stylesheet() -> String {
    format!(
        "window.lanterna, .lanterna-surface {{ background-color: {WINDOW_BG}; }}\n\
         headerbar.lanterna-header {{ background: transparent; box-shadow: none; border: none; }}\n"
    )
}
