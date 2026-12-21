//! Drawing shared by the four overlay panels (settings, about, shortcuts, playlist): the header with its
//! close button and divider, the proportional scroll bar and the clipped content pass.

use crate::draw::gfx::Canvas;
use crate::draw::icons::Icon;
use crate::platform::util::Rect;
use crate::theme;

/// The close button in the top-right corner of a panel of `width` dip. `clamp_x` keeps it on screen for
/// panels whose width can be smaller than the button (the playlist).
pub fn close_rect(width: f32, clamp_x: bool) -> Rect {
    let x = width - theme::SETTINGS_PAD - 36.0;
    Rect::new(if clamp_x { x.max(0.0) } else { x }, 18.0, 36.0, 36.0)
}

/// What differs between the headers of the panels.
pub struct OverlayHeader<'a> {
    pub title: &'a str,
    /// Width of the title rectangle.
    pub title_w: f32,
    /// Width of the whole panel: places the close button and the divider.
    pub panel_w: f32,
    pub clamp_close: bool,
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
    let close = close_rect(h.panel_w, h.clamp_close);
    c.fill_rrect(
        close,
        close.h / 2.0,
        h.close_fill.unwrap_or(theme::BUTTON_BG),
    );
    c.stroke_rrect(close, close.h / 2.0, c.hairline(), theme::BUTTON_BORDER);
    let _ = c.icon(Icon::Close, close, theme::PANEL_ICON_SIZE, theme::ICON);
    if h.close_focused {
        c.focus(close, close.h / 2.0);
    }
    let divider = Rect::new(
        x,
        theme::SETTINGS_HEADER_H - 10.0,
        (h.panel_w - 2.0 * x).max(0.0),
        c.hairline(),
    );
    c.fill_rrect(divider, 0.0, theme::BUTTON_BORDER);
}

/// Top and height of the scroll-bar thumb of a track starting at `top` and `viewport` tall, or `None` when
/// everything fits. `min_thumb` is the shortest thumb allowed (never more than the track).
fn thumb(
    top: f32,
    viewport: f32,
    scroll: f32,
    max_scroll: f32,
    min_thumb: f32,
) -> Option<(f32, f32)> {
    if max_scroll <= 0.0 {
        return None;
    }
    let h =
        (viewport * viewport / (viewport + max_scroll)).clamp(min_thumb.min(viewport), viewport);
    Some((top + (viewport - h) * scroll / max_scroll, h))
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
    if let Some((y, h)) = thumb(top, viewport, scroll, max_scroll, min_thumb) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_rect_sits_in_the_top_right_corner() {
        let r = close_rect(400.0, false);
        assert_eq!(
            (r.x, r.y, r.w, r.h),
            (400.0 - theme::SETTINGS_PAD - 36.0, 18.0, 36.0, 36.0)
        );
        assert_eq!(close_rect(400.0, true).x, r.x);
    }

    #[test]
    fn close_rect_clamps_only_when_asked() {
        assert!(close_rect(10.0, false).x < 0.0);
        assert_eq!(close_rect(10.0, true).x, 0.0);
    }

    #[test]
    fn thumb_is_absent_when_everything_fits() {
        assert_eq!(thumb(60.0, 300.0, 0.0, 0.0, 0.0), None);
    }

    #[test]
    fn thumb_is_proportional_and_follows_the_scroll() {
        // viewport 300, content 400: the thumb is 300 * 300 / 400 = 225 tall.
        let (y, h) = thumb(60.0, 300.0, 0.0, 100.0, 0.0).unwrap();
        assert_eq!((y, h), (60.0, 225.0));
        let (y, _) = thumb(60.0, 300.0, 100.0, 100.0, 0.0).unwrap();
        assert_eq!(y, 60.0 + 75.0);
        let (y, _) = thumb(60.0, 300.0, 50.0, 100.0, 0.0).unwrap();
        assert_eq!(y, 60.0 + 37.5);
    }

    #[test]
    fn thumb_honours_the_minimum_length() {
        let (_, h) = thumb(0.0, 100.0, 0.0, 10_000.0, 12.0).unwrap();
        assert_eq!(h, 12.0);
        // The minimum never exceeds the track.
        let (_, h) = thumb(0.0, 8.0, 0.0, 10_000.0, 12.0).unwrap();
        assert_eq!(h, 8.0);
    }
}
