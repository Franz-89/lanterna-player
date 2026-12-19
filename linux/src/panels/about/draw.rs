//! Drawing the about panel.

use crate::controls::layout::Rect;
use crate::draw::paint::{Align, Font, Painter};
use crate::i18n;
use crate::panels::about::{AboutPanel, Part as AboutPart};
use crate::panels::panel::Frame;
use crate::panels::panel::frame;
use crate::panels::panel::highlight;
use crate::theme::{self, Color};
use gtk::prelude::*;

// ------------------------------------------------------------------------------------------ about

/// Scale of the lantern picture on the about panel.
pub(crate) const LANTERN_K: f32 = 0.62;

pub fn draw_about(p: &Painter, a: &AboutPanel) {
    let close_bg = highlight(
        a.hot == Some(AboutPart::Close),
        a.pressed == Some(AboutPart::Close),
    );
    let f = Frame {
        title: i18n::menu_about(),
        close_bg,
        close_focused: a.focus_visible && a.focus == AboutPart::Close,
        height: a.height,
        max_scroll: a.max_scroll(),
        scroll: a.scroll,
    };
    frame(p, f, || {
        let x = theme::SETTINGS_PAD;
        let iw = AboutPanel::inner_w();
        let sy = a.scroll;
        let l = a.layout();

        // The lantern of the empty state, scaled down, centred on the panel.
        let k = LANTERN_K;
        p.snap.save();
        p.translate(
            theme::SETTINGS_W / 2.0 - theme::LANTERN_SIZE / 2.0 * k,
            84.0 - sy - theme::LANTERN_TOP * k,
        );
        p.snap.scale(k, k);
        p.lantern(Rect::new(
            0.0,
            0.0,
            theme::LANTERN_SIZE,
            theme::LANTERN_SIZE,
        ));
        p.snap.restore();

        p.text(
            i18n::app_name(),
            Rect::new(x, 140.0 - sy, iw, 44.0),
            Align::Center,
            Font::EMPTY_NAME,
            theme::TEXT,
        );
        p.text(
            &format!("{} {}", i18n::about_version(), a.version),
            a.version_rect(),
            Align::Center,
            Font::EMPTY_HINT,
            theme::TEXT_DIM,
        );
        p.text(
            i18n::about_tagline(),
            Rect::new(x, 212.0 - sy, iw, 24.0),
            Align::Center,
            Font::EMPTY_HINT,
            theme::TEXT,
        );

        let radius = theme::CONTROL_RADIUS;
        for (part, label) in [
            (AboutPart::Licences, i18n::about_open_licenses()),
            (AboutPart::Notices, i18n::about_open_notices()),
        ] {
            let Some(r) = a.part_rect(part) else { continue };
            p.fill_rrect(
                r,
                radius,
                highlight(a.hot == Some(part), a.pressed == Some(part)).unwrap_or(theme::BUTTON_BG),
            );
            p.stroke_rrect(r, radius, p.hairline, theme::BUTTON_BORDER);
            p.stroke_rrect(r.inflate(-1.0, -1.0), radius - 1.0, 1.0, Color::black(0.15));
            p.text(label, r, Align::Center, Font::BUTTON, theme::TEXT);
            if a.focus_visible && a.focus == part {
                p.focus(r, radius);
            }
        }

        p.fill_rrect(
            Rect::new(x, l.separator_y - sy, iw, p.hairline),
            0.0,
            theme::BUTTON_BORDER,
        );
        p.text(
            i18n::about_components(),
            Rect::new(x, l.heading_y - sy, iw, 22.0),
            Align::Left,
            Font::BODY,
            theme::TEXT,
        );

        if a.components.is_empty() {
            p.text(
                i18n::about_no_licenses(),
                a.item_rect(0),
                Align::Left,
                Font::NOTE,
                theme::TEXT_DIM,
            );
            return;
        }
        for (i, comp) in a.components.iter().enumerate() {
            let r = a.item_rect(i);
            if !a.is_visible(r) {
                continue;
            }
            p.text(
                &comp.name,
                Rect::new(r.x, r.y + 3.0, r.w, 20.0),
                Align::Left,
                Font::BODY,
                theme::TEXT,
            );
            p.text(
                &comp.detail(),
                Rect::new(r.x, r.y + 22.0, r.w, 18.0),
                Align::Left,
                Font::NOTE,
                theme::TEXT_DIM,
            );
        }
    });
}
