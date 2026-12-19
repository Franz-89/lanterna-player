//! The geometry of the start screen: the title, the Open button and the Continue watching rows.

use super::*;

// right under it, then the heading and the rows.
pub(super) const TITLE_H: f32 = 38.0;
pub(super) const BUTTON_Y: f32 = 46.0;
pub(super) const BUTTON_H: f32 = 36.0;
pub(super) const HEADING_Y: f32 = 106.0;
pub(super) const HEADING_H: f32 = 21.0;
pub(super) const ROWS_Y: f32 = 134.0;
pub(super) const ROW_PITCH: f32 = 46.0;
pub(super) const BOTTOM_PAD: f32 = 6.0;

/// The focused part (0 is the button, `n` is row `n - 1`) kept inside the `rows` shown now: a
/// window that shrank after the focus moved must not leave it on a row that is gone.
pub fn clamp_focus(item: usize, rows: usize) -> usize {
    item.min(rows)
}

/// How many of `entries` rows fit in a window of this size; 0 shows the plain start screen.
pub fn visible_rows(client: (f32, f32), entries: usize) -> usize {
    let room = client.1 - 16.0 - ROWS_Y - BOTTOM_PAD;
    if room < ROW_PITCH {
        0
    } else {
        entries.min((room / ROW_PITCH) as usize)
    }
}

/// Where everything of the start screen with Continue watching sits in a window of `w` x `h`.
#[derive(Debug, Clone, PartialEq)]
pub struct RecentLayout {
    pub block: Rect,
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
    let height = ROWS_Y + entries as f32 * ROW_PITCH + BOTTOM_PAD;
    let (x, y) = (((w - width) / 2.0).round(), ((h - height) / 2.0).round());
    let button_w = theme::EMPTY_BUTTON_W.min(width);
    Some(RecentLayout {
        block: Rect::new(x, y, width, height),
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
/// above the title when `rows` rows of Continue watching take the lantern's place.
pub fn osd_top(h: f32, header_visible: bool, rows: usize) -> f32 {
    let normal = if header_visible {
        layer::OSD_TOP_UNDER_HEADER
    } else {
        theme::OSD_TOP
    };
    let above = if rows == 0 {
        (h - theme::EMPTY_H) / 2.0 + theme::LANTERN_TOP
    } else {
        ((h - (ROWS_Y + rows as f32 * ROW_PITCH + BOTTOM_PAD)) / 2.0).round()
    };
    normal.min(above - theme::OSD_PILL_H - 8.0).max(6.0)
}
