//! The empty state: a lantern glyph, the app name, a hint and the "open file" button.

use super::bottom_bar::draw_widget;
use super::gfx::{Canvas, Result};
use super::widgets::{Kind, Widget, WidgetId};
use crate::strings;
use crate::theme;
use crate::util::Rect;

pub fn widgets() -> Vec<Widget> {
    let mut open = Widget::new(WidgetId::OpenFile, Kind::TextButton { label: strings::OPEN_FILE });
    open.rect = Rect::new(
        (theme::EMPTY_W - theme::EMPTY_BUTTON_W) / 2.0,
        theme::EMPTY_H - theme::EMPTY_BUTTON_H - 40.0,
        theme::EMPTY_BUTTON_W,
        theme::EMPTY_BUTTON_H,
    );
    vec![open]
}

pub fn lantern(c: &Canvas) -> Result<()> {
    let cx = theme::LANTERN_SIZE / 2.0;
    let warm = theme::WARM;
    let honey = theme::HONEY;
    let cream = theme::CREAM;
    c.fill_glow(cx, 111.0, 110.0, theme::WARM_GLOW)?;
    c.fill_glow(cx, 99.0, 50.0, warm.with_alpha(0.26))?;

    // Bow, domed cap, amber lens and the hot core reflected in the glass.
    c.stroke_rrect(Rect::new(cx - 11.0, theme::LANTERN_TOP, 22.0, 26.0), 11.0, 2.6, warm);
    let lens = Rect::new(cx - 21.0, 73.0, 42.0, 53.0);
    c.wash(lens, 10.0, [honey.faded(0.50), warm.faded(0.15), warm.faded(0.40), honey.faded(0.80)])?;
    c.stroke_rrect(lens, 10.0, 2.0, warm);
    c.fill_rrect(Rect::new(cx - 16.0, 82.0, 2.0, 23.0), 1.0, cream.faded(0.60));
    c.fill_glow(cx, 101.0, 31.0, warm.faded(0.85))?;
    c.fill_rrect(Rect::new(cx - 5.5, 87.0, 11.0, 25.0), 5.5, cream);
    c.fill_rrect(Rect::new(cx - 2.5, 92.0, 5.0, 18.0), 2.5, theme::TEXT);
    for y in [67.0, theme::LANTERN_BASE - 9.0] {
        let cap = Rect::new(cx - 25.0, y, 50.0, 9.0);
        c.wash(cap, 4.5, [cream, warm, warm, honey])?;
        c.rim(cap, 4.5)?;
    }

    Ok(())
}

pub fn draw(c: &Canvas, widgets: &[Widget]) -> Result<()> {
    c.text(strings::APP_NAME, Rect::new(0.0, 142.0, theme::EMPTY_W, 48.0), &c.fonts.empty_name, theme::TEXT);
    c.text(strings::EMPTY_HINT, Rect::new(16.0, 190.0, theme::EMPTY_W - 32.0, 26.0), &c.fonts.empty_hint, theme::TEXT_DIM);
    for w in widgets {
        draw_widget(c, w)?;
    }
    Ok(())
}
