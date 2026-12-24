//! Drawing shared by the four overlay panels (settings, about, shortcuts, playlist): the header with its
//! close button and divider, the proportional scroll bar and the clipped content pass.

use lanterna_core::panels::{close_rect, scroll_thumb};

use crate::draw::gfx::Canvas;
use crate::draw::icons::Icon;
use crate::platform::util::Rect;
use crate::theme;

/// The fill of `part` for the current hover and press; `None` is the resting fill.
pub fn highlight<P: PartialEq>(
    hot: Option<P>,
    pressed: Option<P>,
    part: P,
) -> Option<theme::Color> {
    let part = Some(part);
    lanterna_kit::controls::interaction_highlight(hot == part, pressed == part)
}

/// What differs between the headers of the panels.
pub struct OverlayHeader<'a> {
    pub title: &'a str,
    /// Width of the title rectangle.
    pub title_w: f32,
    /// Width of the whole panel: places the close button and the divider.
    pub panel_w: f32,
    /// Fill of the close button for the current hover and press state; `None` is the resting fill.
    pub close_fill: Option<theme::Color>,
    pub close_focused: bool,
}

/// Title, close button (with its focus ring) and the divider under the header.
pub fn draw_header(c: &Canvas, h: OverlayHeader<'_>) {
    let x = theme::SETTINGS_PAD;
    c.text(
        h.title,
        Rect::new(x, 18.0, h.title_w, 36.0),
        &c.fonts.title,
        theme::TEXT,
    );
    draw_close(c, close_rect(h.panel_w), h.close_fill, h.close_focused);
    draw_divider(c, theme::SETTINGS_HEADER_H - 10.0, h.panel_w);
}

/// The round close button in the corner of a panel.
pub fn draw_close(c: &Canvas, close: Rect, fill: Option<theme::Color>, focused: bool) {
    c.fill_rrect(close, close.h / 2.0, fill.unwrap_or(theme::BUTTON_BG));
    c.stroke_rrect(close, close.h / 2.0, c.hairline(), theme::BUTTON_BORDER);
    let _ = c.icon(Icon::Close, close, theme::PANEL_ICON_SIZE, theme::ICON);
    if focused {
        c.focus(close, close.h / 2.0);
    }
}

/// The line across a panel `panel_w` wide at `y`, under its header or above its footer.
pub fn draw_divider(c: &Canvas, y: f32, panel_w: f32) {
    let x = theme::SETTINGS_PAD;
    let divider = Rect::new(x, y, (panel_w - 2.0 * x).max(0.0), c.hairline());
    c.fill_rrect(divider, 0.0, theme::BUTTON_BORDER);
}

/// The thin proportional scroll bar at `x`.
pub fn draw_scrollbar(
    c: &Canvas,
    top: f32,
    viewport: f32,
    x: f32,
    scroll: f32,
    max_scroll: f32,
    min_thumb: f32,
) {
    if let Some((y, h)) = scroll_thumb(top, viewport, scroll, max_scroll, min_thumb) {
        c.fill_rrect(Rect::new(x, y, 3.0, h), 1.5, theme::SLIDER_BUFFERED);
    }
}

/// Runs `draw` clipped to `rect`, always balancing the clip, including when the drawing failed.
pub fn draw_clipped<T>(c: &Canvas, rect: Rect, draw: impl FnOnce() -> T) -> T {
    c.push_clip(rect);
    let result = draw();
    c.pop_clip();
    result
}
