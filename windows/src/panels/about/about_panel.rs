//! The "About" panel: version, credits and the third-party licences, on the right edge of the window with the same
//! glass look, size and animation as the settings panel. What it lists and how it behaves is the core's; this draws
//! it.

use windows_numerics::Matrix3x2;

pub use lanterna_core::common::components::{Component, parse_components};
use lanterna_core::panels::about::LANTERN_SCALE;
pub use lanterna_core::panels::about::{AboutPanel, Outcome, Part};
use lanterna_core::panels::{inner_width, viewport_height};

use crate::draw::gfx::{Align, Canvas, Result};
use crate::empty_state::empty;
use crate::input::text_of;
use crate::panels::overlay_draw::{
    OverlayHeader, draw_clipped, draw_header, draw_scrollbar, highlight,
};
use crate::platform::util::Rect;
use crate::strings;
use crate::theme;

pub fn draw(p: &AboutPanel, c: &Canvas) -> Result<()> {
    let w = theme::SETTINGS_W;
    let x = theme::SETTINGS_PAD;
    let head = theme::SETTINGS_HEADER_H;
    draw_header(
        c,
        OverlayHeader {
            title: strings::menu_about(),
            title_w: w - 2.0 * x - 44.0,
            panel_w: w,
            close_fill: highlight(p.hot, p.pressed, Part::Close),
            close_focused: p.focus_visible && p.focus == Part::Close,
        },
    );

    let viewport = viewport_height(p.height);
    let result = draw_clipped(c, Rect::new(0.0, head, w, viewport), || draw_content(p, c));
    draw_scrollbar(c, head, viewport, w - 9.0, p.scroll, p.max_scroll(), 0.0);
    result
}

fn draw_content(p: &AboutPanel, c: &Canvas) -> Result<()> {
    let x = theme::SETTINGS_PAD;
    let iw = inner_width();
    let sy = p.scroll;
    let l = p.layout();

    // The lantern of the empty state, scaled down, centred on the panel.
    let mut base = Matrix3x2::default();
    // SAFETY: plain query of the device context's transform, inside BeginDraw/EndDraw.
    unsafe { c.dc.GetTransform(&mut base) };
    let k = LANTERN_SCALE;
    let tx = theme::SETTINGS_W / 2.0 - theme::LANTERN_SIZE / 2.0 * k;
    let ty = 84.0 - sy - theme::LANTERN_TOP * k;
    let scaled = Matrix3x2 {
        m11: k,
        m12: 0.0,
        m21: 0.0,
        m22: k,
        m31: base.m31 + base.m11 * tx,
        m32: base.m32 + base.m22 * ty,
    };
    // SAFETY: the transform is restored below, also when the drawing fails.
    unsafe { c.dc.SetTransform(&scaled) };
    let lantern = empty::lantern(c);
    // SAFETY: as above.
    unsafe { c.dc.SetTransform(&base) };
    lantern?;

    c.text(
        strings::app_name(),
        Rect::new(x, 140.0 - sy, iw, 44.0),
        &c.fonts.empty_name,
        theme::TEXT,
    );
    c.text(
        &strings::about_version_label(&p.version),
        p.version_rect(),
        &c.fonts.empty_hint,
        theme::TEXT_DIM,
    );
    c.text(
        strings::about_tagline(),
        Rect::new(x, 212.0 - sy, iw, 24.0),
        &c.fonts.empty_hint,
        theme::TEXT,
    );

    let radius = theme::CONTROL_RADIUS;
    for (part, label) in [
        (Part::Licences, strings::about_open_licenses()),
        (Part::Notices, strings::about_open_notices()),
    ] {
        let Some(r) = p.part_rect(part) else {
            continue;
        };
        c.fill_rrect(
            r,
            radius,
            highlight(p.hot, p.pressed, part).unwrap_or(theme::BUTTON_BG),
        );
        c.stroke_rrect(r, radius, c.hairline(), theme::BUTTON_BORDER);
        c.stroke_rrect(
            r.inflate(-1.0, -1.0),
            radius - 1.0,
            1.0,
            theme::Color::black(0.15),
        );
        c.label(label, r, Align::Center, theme::TEXT);
        if p.focus_visible && p.focus == part {
            c.focus(r, radius);
        }
    }

    c.fill_rrect(
        Rect::new(x, l.separator_y - sy, iw, c.hairline()),
        0.0,
        theme::BUTTON_BORDER,
    );
    c.text(
        strings::about_components(),
        Rect::new(x, l.heading_y - sy, iw, 22.0),
        &c.fonts.body,
        theme::TEXT,
    );

    if p.components.is_empty() {
        c.text(
            strings::about_no_licenses(),
            p.item_rect(0),
            &c.fonts.note,
            theme::TEXT_DIM,
        );
        return Ok(());
    }
    for (i, comp) in p.components.iter().enumerate() {
        let r = p.item_rect(i);
        if !p.is_visible(r) {
            continue;
        }
        c.text(
            &comp.name,
            Rect::new(r.x, r.y + 3.0, r.w, 20.0),
            &c.fonts.body,
            theme::TEXT,
        );
        c.text(
            &comp.detail(&text_of),
            Rect::new(r.x, r.y + 22.0, r.w, 18.0),
            &c.fonts.note,
            theme::TEXT_DIM,
        );
    }
    Ok(())
}
