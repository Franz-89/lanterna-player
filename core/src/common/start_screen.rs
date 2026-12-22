//! The vertical layout of the start screen with "Continue watching": the title, the Open button
//! right under it, then the heading and the rows. Every app draws it the same, in its own pixels
//! (device-independent pixels or points).

/// Height of the title (the player's name) at the top of the block.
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

/// How many of `entries` rows fit in a window whose client area is `client_height` tall; 0 shows
/// the plain start screen.
pub fn visible_rows(client_height: f32, entries: usize) -> usize {
    let room = client_height - WINDOW_MARGIN - ROWS_Y - BOTTOM_PAD;
    if room < ROW_PITCH {
        0
    } else {
        entries.min((room / ROW_PITCH) as usize)
    }
}

/// Height of the block for `rows` rows already limited by [`visible_rows`].
pub fn block_height(rows: usize) -> f32 {
    ROWS_Y + rows as f32 * ROW_PITCH + BOTTOM_PAD
}

#[cfg(test)]
mod tests;
