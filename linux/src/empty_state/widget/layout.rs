//! The geometry of the start screen: the title, the Open button and the Continue watching rows.

use super::*;

use lanterna_core::common::start_screen;
pub(super) use lanterna_core::common::start_screen::{
    BUTTON_H, BUTTON_Y, HEADING_H, HEADING_Y, ROW_PITCH, ROWS_Y, TITLE_H, lantern_slot,
};

/// The focused part (0 is the button, `n` is row `n - 1`) kept inside the `rows` shown now: a
/// window that shrank after the focus moved must not leave it on a row that is gone.
pub fn clamp_focus(item: usize, rows: usize) -> usize {
    item.min(rows)
}

/// The button that opens a file and, when conversion is offered, the one of "Convert" beside it,
/// in the middle of a block that starts at `x` and is `width` wide. `button` is where the first
/// stands alone.
pub fn split_buttons(button: Rect, x: f32, width: f32, convert: bool) -> (Rect, Option<Rect>) {
    if !convert {
        return (button, None);
    }
    let places = start_screen::buttons(width, button.w, 2);
    let at = |(dx, w): (f32, f32)| Rect::new((x + dx).round(), button.y, w, button.h);
    (at(places[0]), Some(at(places[1])))
}

/// A part of the start screen the pointer or the keyboard can reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Button,
    /// "Convert", beside the button.
    Convert,
    Row(usize),
}

/// How many parts take the keyboard focus with `rows` rows shown.
pub fn parts(rows: usize, convert: bool) -> usize {
    1 + usize::from(convert) + rows
}

/// The part that has the focus when it is on number `item`, in Tab order.
pub fn part_of(item: usize, convert: bool) -> Part {
    match item.checked_sub(1 + usize::from(convert)) {
        Some(row) => Part::Row(row),
        None if item == 0 => Part::Button,
        None => Part::Convert,
    }
}

/// How many of `entries` rows fit under the small lantern in a window of this size; 0 shows the
/// plain start screen.
pub fn visible_rows(client: (f32, f32), entries: usize) -> usize {
    lanterna_core::common::start_screen::visible_rows(client.1, entries)
}

/// Where everything of the start screen with Continue watching sits in a window of `w` x `h`.
#[derive(Debug, Clone, PartialEq)]
pub struct RecentLayout {
    pub block: Rect,
    /// Top left of the small lantern picture (a `LANTERN_SIZE` square scaled by `lantern_scale`
    /// about its centre); its art starts at the top of the block.
    pub lantern: (f32, f32),
    pub lantern_scale: f32,
    pub name: Rect,
    pub heading: Rect,
    pub button: Rect,
    pub rows: Vec<Rect>,
}

/// The block of `entries` rows (already limited by [`visible_rows`]) centred in the window.
pub fn recent_layout(w: f32, h: f32, entries: usize) -> Option<RecentLayout> {
    if entries == 0 {
        return None;
    }
    let width = theme::EMPTY_W.min((w - 20.0).max(1.0));
    let height = lanterna_core::common::start_screen::block_height(entries);
    let (x, block_y) = (((w - width) / 2.0).round(), ((h - height) / 2.0).round());
    // Everything below the lantern keeps the offsets of the block that starts under it.
    let y = block_y + lantern_slot();
    let button_w = theme::EMPTY_BUTTON_W.min(width);
    let (g, k) = (theme::LANTERN_SIZE, theme::LANTERN_COMPACT);
    Some(RecentLayout {
        block: Rect::new(x, block_y, width, height),
        lantern: (
            ((w - g) / 2.0).round(),
            (block_y - g / 2.0 - (theme::LANTERN_TOP - g / 2.0) * k).round(),
        ),
        lantern_scale: k,
        name: Rect::new(x, y, width, TITLE_H),
        heading: Rect::new(x + 12.0, y + HEADING_Y, width - 24.0, HEADING_H),
        button: Rect::new(
            x + (width - button_w) / 2.0,
            y + BUTTON_Y,
            button_w,
            BUTTON_H,
        ),
        rows: (0..entries)
            .map(|i| {
                Rect::new(
                    x + 8.0,
                    y + ROWS_Y + i as f32 * ROW_PITCH,
                    (width - 16.0).max(1.0),
                    ROW_PITCH - 4.0,
                )
            })
            .collect(),
    })
}

/// Where everything of the empty state sits in a window of `w` x `h`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    /// Top left of the lantern picture and its scale about its centre.
    pub lantern: (f32, f32),
    pub lantern_scale: f32,
    pub name: Rect,
    pub hint: Rect,
    pub button: Rect,
}

/// The 448 x 320 block is centred in the window. The lantern shrinks (to 55 %) in a short window,
/// so the lens stays under room for an error message above it; the button never moves alone.
pub fn layout(w: f32, h: f32) -> Layout {
    let (bx, by) = (
        ((w - theme::EMPTY_W) / 2.0).round(),
        ((h - theme::EMPTY_H) / 2.0).round(),
    );
    let g = theme::LANTERN_SIZE;
    let (base, top) = (theme::LANTERN_BASE, theme::LANTERN_TOP);
    let k = ((by + base - theme::OSD_PILL_H - 16.0) / (base - top)).clamp(0.55, 1.0);
    Layout {
        lantern: (
            ((w - g) / 2.0).round(),
            (by + (base - g / 2.0) * (1.0 - k)).round(),
        ),
        lantern_scale: k,
        name: Rect::new(bx, by + 142.0, theme::EMPTY_W, 48.0),
        hint: Rect::new(bx + 16.0, by + 190.0, theme::EMPTY_W - 32.0, 26.0),
        button: Rect::new(
            bx + (theme::EMPTY_W - theme::EMPTY_BUTTON_W) / 2.0,
            by + theme::EMPTY_H - theme::EMPTY_BUTTON_H - 40.0,
            theme::EMPTY_BUTTON_W,
            theme::EMPTY_BUTTON_H,
        ),
    }
}

/// Top of the message pill while the empty state shows: above the lantern, even in a short window;
/// above the small lantern when `rows` rows of Continue watching show.
pub fn osd_top(h: f32, header_visible: bool, rows: usize) -> f32 {
    let normal = if header_visible {
        layer::OSD_TOP_UNDER_HEADER
    } else {
        theme::OSD_TOP
    };
    let above = if rows == 0 {
        (h - theme::EMPTY_H) / 2.0 + theme::LANTERN_TOP
    } else {
        ((h - lanterna_core::common::start_screen::block_height(rows)) / 2.0).round()
    };
    normal.min(above - theme::OSD_PILL_H - 8.0).max(6.0)
}
