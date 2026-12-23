//! The playlist side panel (Ctrl+P): the files of the open file's playlist in playing order, the current one marked,
//! with a close button. The core has its model; this draws it.

pub use lanterna_core::panels::playlist::{Outcome, PanelKey, Part, PlaylistPanel};

use super::panel::{draw_header, draw_scrollbar, highlight};
use crate::controls::layout::Rect;
use crate::draw::paint::{Align, Font, Painter};
use crate::i18n;
use crate::theme;

pub(crate) mod ui;

pub fn draw(l: &PlaylistPanel, p: &Painter) {
    let pad = theme::SETTINGS_PAD;
    let list = l.list_rect();
    let close_bg = highlight(l.hot, l.pressed, Part::Close);
    draw_header(
        p,
        i18n::text(i18n::Key::PlaylistTitle),
        Rect::new(pad, 18.0, (l.width - 2.0 * pad - 44.0).max(0.0), 36.0),
        l.close_rect(),
        close_bg,
        l.focus_visible && l.focus == Part::Close,
        Rect::new(list.x, list.y - 10.0, list.w, p.hairline),
    );
    p.push_clip(list);
    for i in l.visible_rows() {
        let r = l.row_rect(i).inflate(-1.0, -2.0);
        let part = Part::File(i);
        let current = i == l.current;
        if current {
            p.fill_rrect(r, 7.0, theme::WARM.with_alpha(0.16));
            p.fill_rrect(
                Rect::new(r.x + 3.0, r.y + 6.0, 2.0, r.h - 12.0),
                1.0,
                theme::WARM,
            );
        }
        if let Some(bg) = highlight(l.hot, l.pressed, part) {
            p.fill_rrect(r, 7.0, bg);
        }
        p.text(
            &l.names()[i],
            Rect::new(r.x + 12.0, r.y, (r.w - 24.0).max(0.0), r.h),
            Align::Left,
            Font::BODY,
            if current { theme::WARM } else { theme::TEXT },
        );
        if l.focus_visible && l.focus == part {
            p.focus(r, 7.0);
        }
    }
    p.pop();
    let max = l.max_scroll();
    draw_scrollbar(p, l.width - 10.0, list.y, list.h, l.scroll, max, 12.0);
}
