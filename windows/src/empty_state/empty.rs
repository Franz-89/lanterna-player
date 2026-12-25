//! The empty state and its Continue watching rows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lanterna_core::RecentEntry;
use lanterna_core::common::start_screen::{
    self, BUTTON_H, BUTTON_Y, HEADING_H, HEADING_Y, ROW_PITCH, ROWS_Y, TITLE_H, lantern_slot,
};
use lanterna_core::library::recent::{ContinuePolicy, continue_position};

use crate::controls::bottom_bar::draw_widget;
use crate::controls::thumb::Image;
use crate::draw::gfx::{Canvas, Gfx, Result};
use crate::draw::widgets::{Kind, Widget, WidgetId};
use crate::input::text_of;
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

/// How many of `entries` rows fit in a window of this client size; 0 shows the plain start screen.
pub fn visible_rows(client: (f32, f32), entries: usize) -> usize {
    start_screen::visible_rows(client.1, entries)
}

/// Size of the start screen for `entries` rows already limited by [`visible_rows`].
pub fn size(client: (f32, f32), entries: usize) -> (f32, f32) {
    if entries == 0 {
        (theme::EMPTY_W, theme::EMPTY_H)
    } else {
        (
            theme::EMPTY_W.min((client.0 - 20.0).max(1.0)),
            start_screen::block_height(entries),
        )
    }
}

/// The buttons of the start screen, side by side in a block `block_w` wide.
fn buttons(block_w: f32, y: f32, h: f32) -> Vec<Widget> {
    let mut all = vec![(WidgetId::OpenFile, strings::open_file())];
    if lanterna_core::convert::available() {
        all.push((WidgetId::Convert, text_of("convert")));
    }
    let places = start_screen::buttons(block_w, theme::EMPTY_BUTTON_W, all.len());
    all.into_iter()
        .zip(places)
        .map(|((id, label), (x, w))| {
            let mut button = Widget::new(id, Kind::TextButton { label });
            button.rect = Rect::new(x, y, w, h);
            button
        })
        .collect()
}

pub fn widgets() -> Vec<Widget> {
    let y = theme::EMPTY_H - theme::EMPTY_BUTTON_H - 40.0;
    buttons(theme::EMPTY_W, y, theme::EMPTY_BUTTON_H)
}

/// Lays out the start screen; widget order is the Tab order: the buttons, then the rows.
pub fn layout_recent(widgets: &mut Vec<Widget>, entries: &[RecentEntry], client: (f32, f32)) {
    let mut next = self::widgets();
    let entries = &entries[..visible_rows(client, entries.len())];
    if !entries.is_empty() {
        let (w, _) = size(client, entries.len());
        let top = lantern_slot();
        next = buttons(w, top + BUTTON_Y, BUTTON_H);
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
    let is_row = |w: &&Widget| matches!(w.id, WidgetId::Recent(_));
    for (widget, entry) in widgets.iter().filter(is_row).zip(entries) {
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
            c.draw_bitmap_cover(&bitmap, image.width as f32, image.height as f32, thumb, 4.0)?;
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
    for button in widgets.iter().filter(|w| !is_row(w)) {
        draw_widget(c, button)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
