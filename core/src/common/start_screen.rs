//! The vertical layout of the start screen with "Continue watching": the small lantern, the title,
//! the Open button right under it, then the heading and the rows. Every app draws it the same, in its own pixels
//! (device-independent pixels or points).

use crate::theme;

/// Height of the title (the player's name). This and the offsets below start under the lantern slot.
pub const TITLE_H: f32 = 38.0;
/// Where the Open button starts, and its height.
pub const BUTTON_Y: f32 = 46.0;
pub const BUTTON_H: f32 = 36.0;
/// Where the heading of the rows starts, and its height.
pub const HEADING_Y: f32 = 106.0;
pub const HEADING_H: f32 = 21.0;
/// Where the first row starts, and the distance from one row to the next.
pub const ROWS_Y: f32 = 134.0;
pub const ROW_PITCH: f32 = 46.0;
/// Space under the last row.
pub const BOTTOM_PAD: f32 = 6.0;
/// What the window keeps free around the block, top and bottom together.
const WINDOW_MARGIN: f32 = 16.0;

/// Height of the small lantern and the gap under it: the block starts with this much room above
/// the title.
pub fn lantern_slot() -> f32 {
    (theme::LANTERN_BASE - theme::LANTERN_TOP) * theme::LANTERN_COMPACT + theme::LANTERN_COMPACT_GAP
}

/// Space between two buttons of the start screen.
pub const BUTTON_GAP: f32 = 12.0;

/// Where `count` buttons stand side by side in the middle of a block `block_w` wide, each
/// `button_w` wide when there is room: their left edges and widths.
pub fn buttons(block_w: f32, button_w: f32, count: usize) -> Vec<(f32, f32)> {
    let gaps = BUTTON_GAP * count.saturating_sub(1) as f32;
    let w = button_w.min(((block_w - gaps) / count.max(1) as f32).max(0.0));
    let start = (block_w - w * count as f32 - gaps) / 2.0;
    (0..count)
        .map(|i| (start + i as f32 * (w + BUTTON_GAP), w))
        .collect()
}

/// How many of `entries` rows fit under the small lantern in a window whose client area is
/// `client_height` tall; 0 shows the plain start screen.
pub fn visible_rows(client_height: f32, entries: usize) -> usize {
    let room = client_height - WINDOW_MARGIN - lantern_slot() - ROWS_Y - BOTTOM_PAD;
    if room < ROW_PITCH {
        0
    } else {
        entries.min((room / ROW_PITCH) as usize)
    }
}

/// Height of the block (lantern slot included) for `rows` rows already limited by
/// [`visible_rows`].
pub fn block_height(rows: usize) -> f32 {
    lantern_slot() + ROWS_Y + rows as f32 * ROW_PITCH + BOTTOM_PAD
}

#[cfg(test)]
mod tests;
