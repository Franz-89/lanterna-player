//! The empty state and its Continue watching rows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lanterna_core::RecentEntry;

use super::bottom_bar::draw_widget;
use super::gfx::{Canvas, Gfx, Result};
use super::thumb::Image;
use super::widgets::{Kind, Widget, WidgetId};
pub use lanterna_kit::controls::draw_lantern;

use crate::strings;
use crate::theme;
use crate::util::Rect;

pub const CONTINUE_LIMIT: usize = 5;

/// Key of a row's thumbnail: the file and the position it shows, so a moved entry gets a new image.
pub fn thumb_key(entry: &RecentEntry) -> (PathBuf, u64) {
    (entry.path.clone(), resume_position(entry).unwrap_or(0.0).to_bits())
}

pub fn recent_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

fn progress(entry: &RecentEntry) -> f32 {
    if entry.duration > 0.0 && entry.duration.is_finite() && entry.position.is_finite() {
        (entry.position / entry.duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

/// Seconds before the end from which a file counts as finished (the resume rules' end margin).
fn end_margin() -> f64 {
    lanterna_core::ResumeRules::default().end_margin
}

/// A file watched to the end has nothing to continue: it stays in Open recent only.
pub fn is_finished(entry: &RecentEntry) -> bool {
    progress(entry) >= 0.95
        || (entry.position > 0.0 && entry.duration.is_finite() && entry.position.is_finite() && entry.duration - entry.position < end_margin())
}

pub fn resume_position(entry: &RecentEntry) -> Option<f64> {
    let progress = progress(entry);
    (progress > 0.0 && !is_finished(entry)).then_some(entry.position)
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

/// How many of `entries` rows fit in a window of this client size; 0 shows the plain start screen.
pub fn visible_rows(client: (f32, f32), entries: usize) -> usize {
    let room = client.1 - 16.0 - ROWS_Y - BOTTOM_PAD;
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
        (theme::EMPTY_W.min((client.0 - 20.0).max(1.0)), ROWS_Y + entries as f32 * ROW_PITCH + BOTTOM_PAD)
    }
}

pub fn widgets() -> Vec<Widget> {
    let mut open = Widget::new(WidgetId::OpenFile, Kind::TextButton { label: strings::open_file() });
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
        next[0].rect = Rect::new((w - button_w) / 2.0, BUTTON_Y, button_w, BUTTON_H);
        for (i, entry) in entries.iter().enumerate() {
            let mut row = Widget::new(WidgetId::Recent(i as u8), Kind::Label { text: recent_name(&entry.path), right_aligned: false });
            row.clickable = true;
            row.rect = Rect::new(8.0, ROWS_Y + i as f32 * ROW_PITCH, (w - 16.0).max(1.0), ROW_PITCH - 4.0);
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

pub fn draw(c: &Canvas, widgets: &[Widget]) -> Result<()> {
    c.text(strings::app_name(), Rect::new(0.0, 142.0, theme::EMPTY_W, 48.0), &c.fonts.empty_name, theme::TEXT);
    c.text(strings::empty_hint(), Rect::new(16.0, 190.0, theme::EMPTY_W - 32.0, 26.0), &c.fonts.empty_hint, theme::TEXT_DIM);
    for w in widgets {
        draw_widget(c, w)?;
    }
    Ok(())
}

pub fn draw_recent(
    c: &Canvas, gfx: &Gfx, w: f32, widgets: &[Widget], entries: &[RecentEntry], images: &HashMap<(PathBuf, u64), Image>,
) -> Result<()> {
    c.text(strings::app_name(), Rect::new(0.0, 0.0, w, TITLE_H), &c.fonts.empty_name, theme::TEXT);
    c.text(strings::text(strings::Key::ContinueWatching), Rect::new(12.0, HEADING_Y, w - 24.0, HEADING_H), &c.fonts.body, theme::TEXT_DIM);
    for (widget, entry) in widgets.iter().skip(1).zip(entries) {
        let r = widget.rect;
        c.fill_rrect(r, 6.0, if widget.pressed { theme::PRESSED_BG } else { theme::BUTTON_BG });
        if widget.focused {
            c.stroke_rrect(r, 6.0, 1.5, theme::FOCUS_RING);
        }
        let thumb_h = (r.h - 6.0).max(1.0);
        let thumb = Rect::new(r.x + 4.0, r.y + 3.0, thumb_h * 16.0 / 9.0, thumb_h);
        c.fill_rrect(thumb, 4.0, theme::THUMB_PLACEHOLDER);
        if let Some(image) = images.get(&thumb_key(entry)) {
            let bitmap = gfx.bitmap_from_bgra(image.width, image.height, &image.bgra, image.width * 4)?;
            c.draw_bitmap_rounded(&bitmap, image.width as f32, image.height as f32, thumb, 4.0)?;
        }
        let x = thumb.right() + 10.0;
        let width = (r.right() - x - 10.0).max(1.0);
        if let Kind::Label { text, .. } = &widget.kind {
            c.text(text, Rect::new(x, r.y, width, (r.h - 4.0).max(1.0)), &c.fonts.body, theme::TEXT);
        }
        let bar = Rect::new(x, r.y + r.h - 5.0, width, 2.0);
        c.fill_rrect(bar, 1.0, theme::SLIDER_REST);
        let fraction = progress(entry);
        if fraction > 0.0 {
            c.fill_rrect(Rect::new(bar.x, bar.y, bar.w * fraction, bar.h), 1.0, theme::WARM);
        }
    }
    draw_widget(c, &widgets[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_rows_use_file_names_and_valid_progress() {
        let mut entry = RecentEntry { path: PathBuf::from("Media/Films/A & B.mkv"), position: 15.0, duration: 60.0, opened_at: 1 };
        assert_eq!(recent_name(&entry.path), "A & B.mkv");
        assert_eq!(progress(&entry), 0.25);
        assert_eq!(resume_position(&entry), Some(15.0));
        entry.position = 61.0;
        assert_eq!(progress(&entry), 1.0);
        assert_eq!(resume_position(&entry), None);
        entry.position = f64::NAN;
        assert_eq!(progress(&entry), 0.0);
        let client = (683.0, 330.0);
        let mut rows = widgets();
        let entries = vec![entry; CONTINUE_LIMIT];
        let fit = visible_rows(client, entries.len());
        assert_eq!(fit, 3);
        layout_recent(&mut rows, &entries, client);
        assert_eq!(rows.len(), 1 + fit);
        assert!(rows.iter().all(Widget::is_interactive));
        assert_eq!(rows[0].id, WidgetId::OpenFile);
        let (_, h) = size(client, fit);
        assert!(h <= client.1 - 16.0);
        // Visual order is Tab order: the button, then the rows from top to bottom, none overlapping.
        for pair in rows.windows(2) {
            assert!(pair[0].rect.y + pair[0].rect.h <= pair[1].rect.y);
        }
        assert!(rows.last().is_some_and(|r| r.rect.y + r.rect.h <= h));
        assert_eq!(visible_rows((683.0, 120.0), 5), 0);
    }

    #[test]
    fn thumbnail_key_follows_the_position_shown() {
        let mut entry = RecentEntry { path: PathBuf::from("a.mkv"), position: 100.0, duration: 3600.0, opened_at: 1 };
        let first = thumb_key(&entry);
        entry.position = 900.0;
        assert_ne!(first, thumb_key(&entry));
        assert_eq!(first.0, thumb_key(&entry).0);
    }

    #[test]
    fn finished_files_are_not_continued() {
        let mut entry = RecentEntry { path: PathBuf::from("a.mkv"), position: 600.0, duration: 3600.0, opened_at: 1 };
        assert!(!is_finished(&entry));
        entry.position = 3580.0;
        assert!(is_finished(&entry));
        assert_eq!(resume_position(&entry), None);
        entry.position = 3500.0;
        entry.duration = 3700.0;
        assert!(!is_finished(&entry));
        entry.position = 0.0;
        assert!(!is_finished(&entry));
    }
}
