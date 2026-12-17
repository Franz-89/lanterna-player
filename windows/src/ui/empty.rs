//! The empty state: a lantern glyph, the app name, a hint and the "open file" button.

use super::bottom_bar::draw_widget;
use super::gfx::{Canvas, Result};
use super::widgets::{Kind, Widget, WidgetId};
use crate::strings;
use crate::theme;
use crate::util::Rect;

pub fn widgets() -> Vec<Widget> {
    // i18n: rebuilt on language change in step 5
    let mut open = Widget::new(WidgetId::OpenFile, Kind::TextButton { label: strings::open_file() });
    open.rect = Rect::new(
        (theme::EMPTY_W - theme::EMPTY_BUTTON_W) / 2.0,
        theme::EMPTY_H - theme::EMPTY_BUTTON_H - 40.0,
        theme::EMPTY_BUTTON_W,
        theme::EMPTY_BUTTON_H,
    );
    vec![open]
}

pub fn lantern(c: &Canvas) -> Result<()> {
    draw_lantern(c, theme::LANTERN_SIZE / 2.0, 90.0, 1.0)
}

pub fn draw_lantern(c: &Canvas, cx: f32, cy: f32, s: f32) -> Result<()> {
    let y = |v| cy + (v - 90.0) * s;
    let rect = |x, top, w, h| Rect::new(cx + x * s, y(top), w * s, h * s);
    let warm = theme::WARM;
    let honey = theme::HONEY;
    let cream = theme::CREAM;
    c.fill_glow(cx, y(111.0), 110.0 * s, theme::WARM_GLOW)?;
    c.fill_glow(cx, y(99.0), 50.0 * s, warm.with_alpha(0.26))?;

    // Bow, domed cap, amber lens and the hot core reflected in the glass.
    c.stroke_rrect(rect(-11.0, theme::LANTERN_TOP, 22.0, 26.0), 11.0 * s, 2.6 * s, warm);
    let lens = rect(-21.0, 73.0, 42.0, 53.0);
    c.wash(lens, 10.0 * s, [honey.faded(0.50), warm.faded(0.15), warm.faded(0.40), honey.faded(0.80)])?;
    c.stroke_rrect(lens, 10.0 * s, 2.0 * s, warm);
    c.fill_rrect(rect(-16.0, 82.0, 2.0, 23.0), s, cream.faded(0.60));
    c.fill_glow(cx, y(101.0), 31.0 * s, warm.faded(0.85))?;
    c.fill_rrect(rect(-5.5, 87.0, 11.0, 25.0), 5.5 * s, cream);
    c.fill_rrect(rect(-2.5, 92.0, 5.0, 18.0), 2.5 * s, theme::TEXT);
    for y in [67.0, theme::LANTERN_BASE - 9.0] {
        let cap = rect(-25.0, y, 50.0, 9.0);
        c.wash(cap, 4.5 * s, [cream, warm, warm, honey])?;
        c.rim(cap, 4.5 * s)?;
    }

    Ok(())
}

pub fn draw(c: &Canvas, widgets: &[Widget]) -> Result<()> {
    c.text(strings::app_name(), Rect::new(0.0, 142.0, theme::EMPTY_W, 48.0), &c.fonts.empty_name, theme::TEXT);
    c.text(strings::empty_hint(), Rect::new(16.0, 190.0, theme::EMPTY_W - 32.0, 26.0), &c.fonts.empty_hint, theme::TEXT_DIM);
    for w in widgets {
        draw_widget(c, w)?;
    }
    Ok(())
}
