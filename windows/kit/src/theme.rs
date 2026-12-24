//! Every colour, size, duration and font of the interface, in one place.
//! Sizes are device-independent pixels (1 dip = 1/96 inch) unless stated otherwise.
//!
//! The values that are the same in the Windows, Linux and macOS apps come from
//! `shared/theme/theme.toml` through the core (`lanterna_core::theme`). What stays
//! here exists only on Windows (and Linux), or has another value on the Mac.

use std::time::Duration;

pub use lanterna_core::theme::*;

// ---- colours
/// The dark mark of the warning icon: the shared `INK`.
pub const NOTICE_WARNING_MARK: Color = INK;

// ---- bottom bar
// Not in the Mac theme (it has no such constant).
/// Space kept between subtitles and the top edge of the bar while it is shown.
pub const SUBTITLE_BAR_GAP: f32 = 8.0;

// ---- photo editor
/// The curves of the photo editor, one colour for each channel (the curve of all of them is white).
pub const CHANNEL_RED: Color = Color::rgba(1.0, 0.42, 0.40, 1.0);
pub const CHANNEL_GREEN: Color = Color::rgba(0.42, 0.86, 0.48, 1.0);
pub const CHANNEL_BLUE: Color = Color::rgba(0.45, 0.66, 1.0, 1.0);

// ---- OSD, glyph, tooltip, empty state
// Windows and Mac (`Theme.osdTopBelowTitle`, same 54) only: the Linux theme has no such constant.
pub const OSD_BELOW_TITLE_TOP: f32 = 54.0;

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
