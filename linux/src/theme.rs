//! Every colour, size, duration and font of the interface, in one place.
//! Sizes are logical pixels (1 px = 1 dip on Windows), durations are the same as on Windows.
//!
//! The values that are the same in the Windows, Linux and macOS apps come from
//! `shared/theme/theme.toml` through the core (`lanterna_core::theme`). What stays
//! here exists only on Linux (and Windows), or has another value on the Mac.

use std::time::Duration;

pub use lanterna_core::theme::*;

// ---- colours
/// The dark mark of the warning icon: the shared `INK`.
pub const NOTICE_WARNING_MARK: Color = INK;

// ---- bottom bar
// Windows and Linux only: not in the Mac theme.
/// Space kept between subtitles and the top edge of the bar while it is shown.
pub const SUBTITLE_BAR_GAP: f32 = 8.0;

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

// ---- fonts
// Windows and Linux only: the Mac uses the system font and SF Symbols (`FONT_COMPASS` is a literal 11 in `Theme.compassFont`).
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

// ---- photo editor
// Windows and Linux only: not in the Mac theme.
/// The curves of the photo editor, one colour for each channel (the curve of all of them is white).
pub const CHANNEL_RED: Color = Color::rgba(1.0, 0.42, 0.40, 1.0);
pub const CHANNEL_GREEN: Color = Color::rgba(0.42, 0.86, 0.48, 1.0);
pub const CHANNEL_BLUE: Color = Color::rgba(0.45, 0.66, 1.0, 1.0);
