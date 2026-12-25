//! The audio window: the width of the compact one and the height of the panel under it, each kept
//! between launches in a file of its own next to the settings and fitted to the screen (the minimum
//! and the default are the caller's, from the theme), where the cover and the texts sit, the height
//! of the content and where the window goes. Every app asks here and does its own drawing and window
//! calls. Sizes are device-independent pixels or points, `y` growing downwards.

use std::path::Path;

use super::util::write_atomic;
use crate::controls::Rect;
use crate::error::Result;
use crate::theme;

const FILE: &str = "audio-width";
const PANEL_FILE: &str = "audio-panel-height";

const TITLE_H: f32 = 26.0;
const DETAILS_H: f32 = 20.0;
/// Where the first text line of the compact window starts, below the top of the cover.
const COMPACT_TEXT_Y: f32 = 6.0;
/// Gap between the big cover and the title under it.
const COVER_GAP: f32 = 12.0;
/// Widest the block under a big cover grows, so the text stays readable on a huge screen.
const BLOCK_MAX_W: f32 = 560.0;

/// The whole number in `file`; `None` when the file cannot be read or holds something else.
fn load_number(dir: &Path, file: &str) -> Option<u32> {
    std::fs::read_to_string(dir.join(file))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Written atomically: two quick saves never leave a half-written number.
fn save_number(dir: &Path, file: &str, number: u32) -> Result<()> {
    write_atomic(&dir.join(file), number.to_string().as_bytes())
}

/// The remembered width, raised to `min` when it is smaller; `None` when the file is missing or
/// not a number.
pub fn load_width(dir: &Path, min: u32) -> Option<u32> {
    load_number(dir, FILE).map(|w| w.max(min))
}

/// Remembers the width.
pub fn save_width(dir: &Path, width: u32) -> Result<()> {
    save_number(dir, FILE, width)
}

/// The width the compact window opens with: the remembered one, or `default`, never wider than
/// `max` (the screen, when known) and never under `min`.
pub fn fit_width(remembered: Option<u32>, default: u32, min: u32, max: Option<u32>) -> u32 {
    remembered
        .unwrap_or(default)
        .min(max.unwrap_or(u32::MAX))
        .max(min)
}

/// The remembered height of the panel, raised to `min` when it is smaller; `None` when the file is
/// missing, cannot be read or is not a number.
pub fn load_panel_height(dir: &Path, min: u32) -> Option<u32> {
    load_number(dir, PANEL_FILE).map(|h| h.max(min))
}

/// Remembers the height of the panel.
pub fn save_panel_height(dir: &Path, height: u32) -> Result<()> {
    save_number(dir, PANEL_FILE, height)
}

/// The height the panel opens with: the remembered one, or `default`, never under `min` and never
/// over `max` (the room left on the screen, when known), which wins when it is under `min`.
pub fn fit_panel_height(remembered: Option<u32>, default: u32, min: u32, max: Option<u32>) -> u32 {
    remembered
        .unwrap_or(default)
        .max(min)
        .min(max.unwrap_or(u32::MAX))
}

/// Where the cover and the texts of an audio file sit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioLayout {
    /// The block the cover and the texts live in, in content coordinates.
    pub bounds: Rect,
    /// The rest is relative to the block.
    pub cover: Rect,
    pub title: Rect,
    pub details: Option<Rect>,
    /// Full screen: the texts are centred under the cover.
    pub centered: bool,
}

/// Cover, title and details for a content area `w` x `h`. `compact` is the small window (cover at
/// the left, texts above the bar); otherwise the full-screen view (big cover centred, texts under
/// it, above the bar). `details` tells whether there is a second line.
pub fn layout(w: f32, h: f32, compact: bool, details: bool) -> AudioLayout {
    let pad = theme::AUDIO_PAD;
    if compact {
        let side = (h - 2.0 * pad).max(0.0);
        let bounds = Rect::new(pad, pad, (w - 2.0 * pad).max(0.0), side);
        let x = side + pad;
        let text_w = (bounds.w - x).max(0.0);
        // A single line sits in the middle of the two.
        let title_y = if details {
            COMPACT_TEXT_Y
        } else {
            COMPACT_TEXT_Y + DETAILS_H / 2.0
        };
        return AudioLayout {
            bounds,
            cover: Rect::new(0.0, 0.0, side, side),
            title: Rect::new(x, title_y, text_w, TITLE_H),
            details: details.then_some(Rect::new(x, COMPACT_TEXT_Y + TITLE_H, text_w, DETAILS_H)),
            centered: false,
        };
    }
    let side = w.min(h) * theme::AUDIO_COVER_FRACTION;
    let width = (w - 2.0 * pad).clamp(side, side.max(BLOCK_MAX_W));
    let title_y = side + COVER_GAP;
    let height = title_y + TITLE_H + if details { DETAILS_H } else { 0.0 };
    let bottom = h - theme::BAR_H - 2.0 * theme::BAR_MARGIN;
    let y = ((h - side) / 2.0).min(bottom - height).max(0.0);
    AudioLayout {
        bounds: Rect::new((w - width) / 2.0, y, width, height),
        cover: Rect::new((width - side) / 2.0, 0.0, side, side),
        title: Rect::new(0.0, title_y, width, TITLE_H),
        details: details.then_some(Rect::new(0.0, title_y + TITLE_H, width, DETAILS_H)),
        centered: true,
    }
}

/// Content height of the compact window, with the panel when it is open.
pub fn content_height(panel: Option<u32>) -> u32 {
    theme::AUDIO_CLIENT_H + panel.unwrap_or(0)
}

/// The height of the player in a compact window `height` tall: with a panel under it the player
/// keeps its own height at the top, else it takes the whole window.
pub fn player_height(height: f32, panel: bool) -> f32 {
    if panel {
        height.min(theme::AUDIO_CLIENT_H as f32)
    } else {
        height
    }
}

/// The panel in a compact window `width` x `height`: what is under the player.
pub fn panel_rect(width: f32, height: f32) -> Rect {
    let top = theme::AUDIO_CLIENT_H as f32;
    Rect::new(0.0, top, width, (height - top).max(0.0))
}

/// What the player leaves to the panel of a content `height`: the room for it on a screen, or the
/// height the user dragged it to.
pub fn panel_share(height: u32) -> u32 {
    height.saturating_sub(theme::AUDIO_CLIENT_H)
}

/// Where the window goes when it takes `size` (width, height): the top left corner of `current`
/// stays, and it is pushed back inside `area`. A window larger than `area` starts at its top left.
/// `y` grows downwards; macOS converts.
pub fn place(current: Rect, size: (f32, f32), area: Rect) -> Rect {
    let (w, h) = size;
    let x = current.x.min(area.right() - w).max(area.x);
    let y = current.y.min(area.bottom() - h).max(area.y);
    Rect::new(x, y, w, h)
}

#[cfg(test)]
mod tests;
