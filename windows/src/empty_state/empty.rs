//! The empty state and its Continue watching rows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lanterna_core::RecentEntry;
use lanterna_core::library::recent::{ContinuePolicy, continue_position};

use crate::controls::bottom_bar::draw_widget;
use crate::controls::thumb::Image;
use crate::draw::gfx::{Canvas, Gfx, Result};
use crate::draw::widgets::{Kind, Widget, WidgetId};
pub use lanterna_kit::controls::draw_lantern;

use crate::platform::util::Rect;
use crate::strings;
use crate::theme;

pub use lanterna_core::library::recent::progress;

/// Where Continue watching resumes the entry; `None` when it starts from the beginning.
pub fn resume_position(entry: &RecentEntry) -> Option<f64> {
    continue_position(entry, ContinuePolicy::default())
}

/// Key of a row's thumbnail: the file and the position it shows, so a moved entry gets a new image.
pub fn thumb_key(entry: &RecentEntry) -> (PathBuf, u64) {
    (
        entry.path.clone(),
        resume_position(entry).unwrap_or(0.0).to_bits(),
    )
}

pub fn recent_name(path: &Path) -> String {
    lanterna_core::media::address::display_name(path)
}

// Vertical layout, in DIPs, of the start screen with Continue watching: the title, the Open button
// right under it, then the heading and the rows.
const TITLE_H: f32 = 38.0;
const BUTTON_Y: f32 = 46.0;
const BUTTON_H: f32 = 36.0;
const HEADING_Y: f32 = 106.0;
const HEADING_H: f32 = 21.0;
const ROWS_Y: f32 = 134.0;
const ROW_PITCH: f32 = 46.0;
const BOTTOM_PAD: f32 = 6.0;

/// Height of the small lantern and the gap under it: the start screen with Continue watching
/// starts with this much room above the title.
pub fn lantern_slot() -> f32 {
    (theme::LANTERN_BASE - theme::LANTERN_TOP) * theme::LANTERN_COMPACT + theme::LANTERN_COMPACT_GAP
}

/// How many of `entries` rows fit under the small lantern in a window of this client size; 0 shows
/// the plain start screen.
pub fn visible_rows(client: (f32, f32), entries: usize) -> usize {
    let room = client.1 - 16.0 - lantern_slot() - ROWS_Y - BOTTOM_PAD;
    if room < ROW_PITCH {
        0
    } else {
        entries.min((room / ROW_PITCH) as usize)
    }
}

/// Size of the start screen for `entries` rows already limited by [`visible_rows`].
pub fn size(client: (f32, f32), entries: usize) -> (f32, f32) {
    if entries == 0 {
        (theme::EMPTY_W, theme::EMPTY_H)
    } else {
        (
            theme::EMPTY_W.min((client.0 - 20.0).max(1.0)),
            lantern_slot() + ROWS_Y + entries as f32 * ROW_PITCH + BOTTOM_PAD,
        )
    }
}

pub fn widgets() -> Vec<Widget> {
    let mut open = Widget::new(
        WidgetId::OpenFile,
        Kind::TextButton {
            label: strings::open_file(),
        },
    );
    open.rect = Rect::new(
        (theme::EMPTY_W - theme::EMPTY_BUTTON_W) / 2.0,
        theme::EMPTY_H - theme::EMPTY_BUTTON_H - 40.0,
        theme::EMPTY_BUTTON_W,
        theme::EMPTY_BUTTON_H,
    );
    vec![open]
}

/// Lays out the start screen; widget order is the Tab order: the Open button, then the rows.
pub fn layout_recent(widgets: &mut Vec<Widget>, entries: &[RecentEntry], client: (f32, f32)) {
    let mut next = self::widgets();
    let entries = &entries[..visible_rows(client, entries.len())];
    if !entries.is_empty() {
        let (w, _) = size(client, entries.len());
        let button_w = theme::EMPTY_BUTTON_W.min(w);
        let top = lantern_slot();
        next[0].rect = Rect::new((w - button_w) / 2.0, top + BUTTON_Y, button_w, BUTTON_H);
        for (i, entry) in entries.iter().enumerate() {
            let mut row = Widget::new(
                WidgetId::Recent(i as u8),
                Kind::Label {
                    text: recent_name(&entry.path),
                    right_aligned: false,
                },
            );
            row.clickable = true;
            row.rect = Rect::new(
                8.0,
                top + ROWS_Y + i as f32 * ROW_PITCH,
                (w - 16.0).max(1.0),
                ROW_PITCH - 4.0,
            );
            next.push(row);
        }
    }
    for (old, new) in widgets.iter().zip(&mut next) {
        if old.id == new.id && old.kind == new.kind {
            new.focused = old.focused;
            new.pressed = old.pressed;
            new.hot = old.hot;
            new.hover_t = old.hover_t;
        }
    }
    *widgets = next;
}

pub fn lantern(c: &Canvas) -> Result<()> {
    draw_lantern(c, theme::LANTERN_SIZE / 2.0, 90.0, 1.0)
}

/// Top of the lantern layer (a `LANTERN_SIZE` square scaled by `k` about its centre) that puts the
/// art row `art_y` of the unscaled square at `y` on screen.
pub fn lantern_offset_y(y: f32, art_y: f32, k: f32) -> f32 {
    let c = theme::LANTERN_SIZE / 2.0;
    y - c - (art_y - c) * k
}

pub fn draw(c: &Canvas, widgets: &[Widget]) -> Result<()> {
    c.text(
        strings::app_name(),
        Rect::new(0.0, 142.0, theme::EMPTY_W, 48.0),
        &c.fonts.empty_name,
        theme::TEXT,
    );
    c.text(
        strings::empty_hint(),
        Rect::new(16.0, 190.0, theme::EMPTY_W - 32.0, 26.0),
        &c.fonts.empty_hint,
        theme::TEXT_DIM,
    );
    for w in widgets {
        draw_widget(c, w)?;
    }
    Ok(())
}

pub fn draw_recent(
    c: &Canvas,
    gfx: &Gfx,
    w: f32,
    widgets: &[Widget],
    entries: &[RecentEntry],
    images: &HashMap<(PathBuf, u64), Image>,
) -> Result<()> {
    c.text(
        strings::app_name(),
        Rect::new(0.0, lantern_slot(), w, TITLE_H),
        &c.fonts.empty_name,
        theme::TEXT,
    );
    c.text(
        strings::text(strings::Key::ContinueWatching),
        Rect::new(12.0, lantern_slot() + HEADING_Y, w - 24.0, HEADING_H),
        &c.fonts.body,
        theme::TEXT_DIM,
    );
    for (widget, entry) in widgets.iter().skip(1).zip(entries) {
        let r = widget.rect;
        c.fill_rrect(
            r,
            6.0,
            if widget.pressed {
                theme::PRESSED_BG
            } else {
                theme::BUTTON_BG
            },
        );
        if widget.focused {
            c.stroke_rrect(r, 6.0, 1.5, theme::FOCUS_RING);
        }
        let thumb_h = (r.h - 6.0).max(1.0);
        let thumb = Rect::new(r.x + 4.0, r.y + 3.0, thumb_h * 16.0 / 9.0, thumb_h);
        c.fill_rrect(thumb, 4.0, theme::THUMB_PLACEHOLDER);
        if let Some(image) = images.get(&thumb_key(entry)) {
            let bitmap =
                gfx.bitmap_from_bgra(image.width, image.height, &image.bgra, image.width * 4)?;
            c.draw_bitmap_rounded(&bitmap, image.width as f32, image.height as f32, thumb, 4.0)?;
        }
        let x = thumb.right() + 10.0;
        let width = (r.right() - x - 10.0).max(1.0);
        if let Kind::Label { text, .. } = &widget.kind {
            c.text(
                text,
                Rect::new(x, r.y, width, (r.h - 4.0).max(1.0)),
                &c.fonts.body,
                theme::TEXT,
            );
        }
        let bar = Rect::new(x, r.y + r.h - 5.0, width, 2.0);
        c.fill_rrect(bar, 1.0, theme::SLIDER_REST);
        let fraction = progress(entry);
        if fraction > 0.0 {
            c.fill_rrect(
                Rect::new(bar.x, bar.y, bar.w * fraction, bar.h),
                1.0,
                theme::WARM,
            );
        }
    }
    draw_widget(c, &widgets[0])
}

#[cfg(test)]
mod tests;
