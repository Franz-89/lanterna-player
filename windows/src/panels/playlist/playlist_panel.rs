//! The playlist overlay. The rows, the keyboard selection and the geometry are the core's; this draws them.

pub use lanterna_core::panels::playlist::{PanelKey, Part, PlaylistPanel};

use crate::draw::gfx::{Canvas, Result};
use crate::panels::overlay_draw::{OverlayHeader, draw_header, draw_scrollbar, highlight};
use crate::platform::util::Rect;
use crate::strings::{self, Key};
use crate::theme;

pub fn draw(p: &PlaylistPanel, c: &Canvas) -> Result<()> {
    let pad = theme::SETTINGS_PAD;
    draw_header(
        c,
        OverlayHeader {
            title: strings::text(Key::PlaylistTitle),
            title_w: (p.width - 2.0 * pad - 44.0).max(0.0),
            panel_w: p.width,
            close_fill: highlight(p.hot, p.pressed, Part::Close),
            close_focused: p.focus_visible && p.focus == Part::Close,
        },
    );
    let list = p.list_rect();
    c.push_clip(list);
    for i in p.visible_rows() {
        let r = p.row_rect(i).inflate(-1.0, -2.0);
        let part = Part::File(i);
        let current = i == p.current;
        if current {
            c.fill_rrect(r, 7.0, theme::WARM.with_alpha(0.16));
            c.fill_rrect(
                Rect::new(r.x + 3.0, r.y + 6.0, 2.0, r.h - 12.0),
                1.0,
                theme::WARM,
            );
        }
        if let Some(bg) = highlight(p.hot, p.pressed, part) {
            c.fill_rrect(r, 7.0, bg);
        }
        let text = Rect::new(r.x + 12.0, r.y, (r.w - 24.0).max(0.0), r.h);
        c.text(
            &p.names()[i],
            text,
            &c.fonts.body,
            if current { theme::WARM } else { theme::TEXT },
        );
        if p.focus_visible && p.focus == part {
            c.focus(r, 7.0);
        }
    }
    c.pop_clip();
    let max = p.max_scroll();
    if max > 0.0 && list.h > 0.0 {
        draw_scrollbar(c, list.y, list.h, p.width - 10.0, p.scroll, max, 12.0);
    }
    Ok(())
}
