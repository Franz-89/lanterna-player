//! The empty state: a lantern glyph, the app name, a hint and the "open file" button.

use super::bottom_bar::draw_widget;
use super::gfx::{Canvas, Result};
use super::widgets::{Kind, Widget, WidgetId};
pub use lanterna_kit::controls::draw_lantern;

use crate::strings;
use crate::theme;
use crate::util::Rect;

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
