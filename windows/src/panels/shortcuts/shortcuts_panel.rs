//! The keyboard shortcuts panel (F1): the core's keyboard table listed by topic, with the keys drawn as small key
//! caps. It takes the overlay slot of the settings and the About panel, but is wider. Its layout and behaviour are the
//! core's; this draws it.

use lanterna_core::input::{Platform, ShortcutEntry as Entry, shortcut_groups};
use lanterna_core::panels::shortcuts::{EntryLayout, Measure};
pub use lanterna_core::panels::shortcuts::{Face, Outcome, Part, ShortcutsPanel};
use lanterna_core::panels::viewport_height;

use crate::draw::gfx::{Align, Canvas, Result};
use crate::input::text_of;
use crate::panels::overlay_draw::{
    OverlayHeader, draw_clipped, draw_header, draw_scrollbar, highlight,
};
use crate::platform::util::Rect;
use crate::strings;
use crate::theme;

/// The panel in the language of the interface, listing the keys that act on what is open (`model_open`: a 3D model).
pub fn shortcuts_panel(
    width: f32,
    height: f32,
    measure: Measure,
    model_open: bool,
) -> ShortcutsPanel {
    let groups = shortcut_groups(Platform::Windows, &text_of, model_open);
    ShortcutsPanel::new(groups, width, height, measure).with_model_open(model_open)
}

pub fn draw(p: &ShortcutsPanel, c: &Canvas) -> Result<()> {
    let w = p.width;
    let x = theme::SETTINGS_PAD;
    let head = theme::SETTINGS_HEADER_H;
    // The panel is wide, so far more of the picture lies behind it than behind the settings: a second
    // coat of the same tint keeps the text legible over bright video.
    c.fill_rrect(
        Rect::new(0.0, 0.0, w, p.height),
        theme::SETTINGS_RADIUS,
        theme::SETTINGS_BG.with_alpha(0.6),
    );
    draw_header(
        c,
        OverlayHeader {
            title: strings::shortcuts_title(),
            title_w: w - 2.0 * x - 44.0,
            panel_w: w,
            close_fill: highlight(p.hot, p.pressed, Part::Close),
            close_focused: p.focus_visible,
        },
    );

    let viewport = viewport_height(p.height);
    draw_clipped(c, Rect::new(0.0, head, w, viewport), || draw_content(p, c));

    // Scroll cues: a fade where more content waits, and a thin bar.
    if p.max_scroll() > 0.0 {
        let band = 6.0;
        for i in 0..5 {
            let a = 0.8 - 0.16 * i as f32;
            let k = i as f32 * band;
            if p.scroll < p.max_scroll() - 1.0 {
                c.fill_rrect(
                    Rect::new(0.0, head + viewport - k - band, w, band),
                    0.0,
                    theme::SETTINGS_BG.with_alpha(a * 0.8),
                );
            }
            if p.scroll > 1.0 {
                c.fill_rrect(
                    Rect::new(0.0, head + k, w, band),
                    0.0,
                    theme::SETTINGS_BG.with_alpha(a * 0.8),
                );
            }
        }
        draw_scrollbar(c, head, viewport, w - 9.0, p.scroll, p.max_scroll(), 0.0);
    }
    Ok(())
}

fn draw_content(p: &ShortcutsPanel, c: &Canvas) {
    for line in p.placed() {
        let r = Rect {
            y: line.rect.y - p.scroll,
            ..line.rect
        };
        if !p.is_visible(r) {
            continue;
        }
        match (&line.entry, &line.parts) {
            (Some(e), Some(parts)) => draw_entry(c, r, &p.groups[line.group].entries[*e], parts),
            _ => {
                c.text(
                    &p.groups[line.group].title,
                    Rect::new(r.x, r.y, r.w, r.h - 4.0),
                    &c.fonts.body,
                    theme::WARM,
                );
                c.fill_rrect(
                    Rect::new(r.x, r.bottom() - c.hairline() - 2.0, r.w, c.hairline()),
                    0.0,
                    theme::BUTTON_BORDER,
                );
            }
        }
    }
}

fn draw_entry(c: &Canvas, r: Rect, e: &Entry, parts: &EntryLayout) {
    let at = |q: Rect| Rect::new(r.x + q.x, r.y + q.y, q.w, q.h);
    for (cap, rect) in &parts.chips {
        let k = at(*rect);
        c.fill_rrect(k, 6.0, theme::Color::white(0.12));
        c.stroke_rrect(k, 6.0, c.hairline(), theme::BUTTON_BORDER);
        c.fill_rrect(
            Rect::new(k.x + 4.0, k.bottom() - 3.0, k.w - 8.0, 1.5),
            0.75,
            theme::Color::black(0.3),
        );
        c.label(
            cap,
            Rect::new(k.x, k.y - 1.0, k.w, k.h),
            Align::Center,
            theme::TEXT,
        );
    }
    for s in &parts.slashes {
        let s = at(*s);
        c.text(
            "/",
            Rect::new(s.x + 4.0, s.y, s.w - 4.0, s.h),
            &c.fonts.note,
            theme::TEXT_DIM,
        );
    }
    c.text(&e.description, at(parts.desc), &c.fonts.note, theme::TEXT);
}
