//! The keyboard shortcuts panel (F1, Ctrl+?): the core's keyboard table listed by topic, with the keys drawn as small
//! key caps. It takes the side slot of the settings and the about panel, but is wider. The core has its model; this
//! draws it.

use lanterna_core::input::{Platform, ShortcutEntry as Entry, shortcut_groups};
use lanterna_core::panels::shortcuts::EntryLayout;
pub use lanterna_core::panels::shortcuts::{Face, Outcome, Part, ShortcutsPanel};
use lanterna_core::panels::viewport_height;

use super::panel::{draw_header, draw_scrollbar, highlight};
use crate::controls::layout::Rect;
use crate::draw::paint::{self, Align, Font, Painter};
use crate::i18n;
use crate::input::text_of;
use crate::theme;

/// The panel in the language of the interface, listing the keys that act on what is open (`model_open`: a 3D model).
/// The widths of the texts are measured on `widget`, once, so the long texts of other languages fit.
pub fn shortcuts_panel(
    widget: &gtk::Widget,
    width: f32,
    height: f32,
    model_open: bool,
) -> ShortcutsPanel {
    let measure = |text: &str, face: Face| match face {
        Face::Cap => paint::text_width(widget, text, Font::BUTTON),
        Face::Desc => paint::text_width(widget, text, Font::NOTE),
    };
    let groups = shortcut_groups(Platform::Linux, &text_of, model_open);
    ShortcutsPanel::new(groups, width, height, &measure).with_model_open(model_open)
}

pub fn draw(s: &ShortcutsPanel, p: &Painter) {
    let w = s.width;
    let x = theme::SETTINGS_PAD;
    let head = theme::SETTINGS_HEADER_H;
    // The panel is wide, so far more of the picture lies behind it than behind the settings: a second
    // coat of the same tint keeps the text legible over bright video.
    p.fill_rrect(
        Rect::new(0.0, 0.0, w, s.height),
        theme::SETTINGS_RADIUS,
        theme::SETTINGS_BG.with_alpha(0.6),
    );
    let close_bg = highlight(s.hot, s.pressed, Part::Close);
    draw_header(
        p,
        i18n::shortcuts_title(),
        Rect::new(x, 18.0, w - 2.0 * x - 44.0, 36.0),
        s.close_rect(),
        close_bg,
        s.focus_visible,
        Rect::new(x, head - 10.0, w - 2.0 * x, p.hairline),
    );

    let viewport = viewport_height(s.height);
    p.push_clip(Rect::new(0.0, head, w, viewport));
    draw_content(s, p);
    p.pop();

    // Scroll cues: a fade where more content waits, and a thin bar.
    if s.max_scroll() > 0.0 {
        let band = 6.0;
        for i in 0..5 {
            let a = 0.8 - 0.16 * i as f32;
            let k = i as f32 * band;
            if s.scroll < s.max_scroll() - 1.0 {
                p.fill_rrect(
                    Rect::new(0.0, head + viewport - k - band, w, band),
                    0.0,
                    theme::SETTINGS_BG.with_alpha(a * 0.8),
                );
            }
            if s.scroll > 1.0 {
                p.fill_rrect(
                    Rect::new(0.0, head + k, w, band),
                    0.0,
                    theme::SETTINGS_BG.with_alpha(a * 0.8),
                );
            }
        }
        draw_scrollbar(p, w - 9.0, head, viewport, s.scroll, s.max_scroll(), 0.0);
    }
}

fn draw_content(s: &ShortcutsPanel, p: &Painter) {
    for q in s.placed() {
        let r = Rect {
            y: q.rect.y - s.scroll,
            ..q.rect
        };
        if !s.is_visible(r) {
            continue;
        }
        match (&q.entry, &q.parts) {
            (Some(e), Some(parts)) => draw_entry(p, r, &s.groups[q.group].entries[*e], parts),
            _ => {
                p.text(
                    &s.groups[q.group].title,
                    Rect::new(r.x, r.y, r.w, r.h - 4.0),
                    Align::Left,
                    Font::BODY,
                    theme::WARM,
                );
                p.fill_rrect(
                    Rect::new(r.x, r.bottom() - p.hairline - 2.0, r.w, p.hairline),
                    0.0,
                    theme::BUTTON_BORDER,
                );
            }
        }
    }
}

fn draw_entry(p: &Painter, r: Rect, e: &Entry, parts: &EntryLayout) {
    let at = |q: Rect| Rect::new(r.x + q.x, r.y + q.y, q.w, q.h);
    for (cap, rect) in &parts.chips {
        let k = at(*rect);
        p.fill_rrect(k, 6.0, theme::Color::white(0.12));
        p.stroke_rrect(k, 6.0, p.hairline, theme::BUTTON_BORDER);
        p.fill_rrect(
            Rect::new(k.x + 4.0, k.bottom() - 3.0, k.w - 8.0, 1.5),
            0.75,
            theme::Color::black(0.3),
        );
        p.text(
            cap,
            Rect::new(k.x, k.y - 1.0, k.w, k.h),
            Align::Center,
            Font::BUTTON,
            theme::TEXT,
        );
    }
    for s in &parts.slashes {
        let s = at(*s);
        p.text(
            "/",
            Rect::new(s.x + 4.0, s.y, s.w - 4.0, s.h),
            Align::Left,
            Font::NOTE,
            theme::TEXT_DIM,
        );
    }
    p.text(
        &e.description,
        at(parts.desc),
        Align::Left,
        Font::NOTE,
        theme::TEXT,
    );
}

#[cfg(test)]
pub(crate) mod tests;
