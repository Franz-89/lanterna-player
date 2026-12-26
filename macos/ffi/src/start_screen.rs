//! The vertical layout of the start screen with the recent files, the same on all three apps
//! (`core::common::start_screen`).

use lanterna_core::common::start_screen as core;

/// The fixed distances of the start screen's block, in points from its top (the other distances start
/// under `lantern_slot`).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct StartScreenMetrics {
    pub title_h: f32,
    pub button_y: f32,
    pub button_h: f32,
    pub heading_y: f32,
    pub heading_h: f32,
    pub rows_y: f32,
    pub row_pitch: f32,
    pub lantern_slot: f32,
}

#[uniffi::export]
pub fn start_screen_metrics() -> StartScreenMetrics {
    StartScreenMetrics {
        title_h: core::TITLE_H,
        button_y: core::BUTTON_Y,
        button_h: core::BUTTON_H,
        heading_y: core::HEADING_Y,
        heading_h: core::HEADING_H,
        rows_y: core::ROWS_Y,
        row_pitch: core::ROW_PITCH,
        lantern_slot: core::lantern_slot(),
    }
}

/// How many of `entries` rows fit in a window `client_height` tall; 0 shows the plain start screen.
#[uniffi::export]
pub fn start_screen_visible_rows(client_height: f32, entries: u32) -> u32 {
    core::visible_rows(client_height, entries as usize) as u32
}

/// Height of the block for `rows` rows already limited by `start_screen_visible_rows`.
#[uniffi::export]
pub fn start_screen_block_height(rows: u32) -> f32 {
    core::block_height(rows as usize)
}

/// Where one of the buttons of the start screen stands in its block.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct StartScreenButton {
    pub x: f32,
    pub width: f32,
}

/// `count` buttons side by side in the middle of a block `block_w` wide, each `button_w` wide when there is room.
#[uniffi::export]
pub fn start_screen_buttons(block_w: f32, button_w: f32, count: u32) -> Vec<StartScreenButton> {
    core::buttons(block_w, button_w, count as usize)
        .into_iter()
        .map(|(x, width)| StartScreenButton { x, width })
        .collect()
}
