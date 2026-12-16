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
        theme::EMPTY_H - theme::EMPTY_BUTTON_H - 28.0,
        theme::EMPTY_BUTTON_W,
        theme::EMPTY_BUTTON_H,
    );
    vec![open]
}

pub fn draw(c: &Canvas, widgets: &[Widget]) -> Result<()> {
    let cx = theme::EMPTY_W / 2.0;
    c.fill_glow(cx, 112.0, 128.0, theme::WARM_GLOW)?;
    c.fill_glow(cx, 118.0, 58.0, theme::WARM.with_alpha(0.28))?;
    // Lantern: handle, caps, glass body and flame.
    let warm = theme::WARM;
    c.stroke_rrect(Rect::new(cx - 12.0, 58.0, 24.0, 26.0), 12.0, 3.0, warm.faded(0.9));
    c.fill_rrect(Rect::new(cx - 24.0, 78.0, 48.0, 9.0), 3.0, warm);
    c.fill_rrect(Rect::new(cx - 20.0, 86.0, 40.0, 56.0), 8.0, warm.with_alpha(0.32));
    c.stroke_rrect(Rect::new(cx - 20.0, 86.0, 40.0, 56.0), 8.0, 2.0, warm.faded(0.95));
    c.fill_rrect(Rect::new(cx - 24.0, 141.0, 48.0, 9.0), 3.0, warm);
    c.fill_rrect(Rect::new(cx - 6.0, 100.0, 12.0, 28.0), 6.0, theme::Color::rgba(1.0, 0.95, 0.80, 0.95));

    c.text(strings::APP_NAME, Rect::new(0.0, 168.0, theme::EMPTY_W, 48.0), &c.fonts.empty_name, theme::TEXT);
    c.text(strings::EMPTY_HINT, Rect::new(16.0, 218.0, theme::EMPTY_W - 32.0, 26.0), &c.fonts.empty_hint, theme::TEXT_DIM);
    for w in widgets {
        draw_widget(c, w);
    }
    Ok(())
}
