//! Geometry of the seek tooltip.

use super::*;

/// Where the seek tooltip goes: its glass body, the picture inside and the lines of text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TooltipGeom {
    pub body: Rect,
    pub image: Option<Rect>,
    /// The chapter name, when there is one: above the time.
    pub chapter: Option<Rect>,
    pub time: Rect,
    /// Corner radius of the body.
    pub radius: f32,
}

/// Places the tooltip above the bar, centred on the pointer and kept inside the window (8 px from
/// each edge). The picture shrinks when the window is too short to hold it above the bar. With a
/// chapter name the text takes two lines: the name, then the time. `time_w` and `chapter_w` are the
/// widths of the two texts.
pub fn tooltip_geometry(
    anchor_x: f32,
    bar_y: f32,
    content_w: f32,
    time_w: f32,
    chapter_w: Option<f32>,
    aspect: f32,
    with_thumb: bool,
) -> TooltipGeom {
    let (pad, caption) = (theme::TOOLTIP_PAD, theme::TOOLTIP_CAPTION_H);
    let aspect = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        16.0 / 9.0
    };
    let text_block = if chapter_w.is_some() { 48.0 } else { caption };
    let th = (theme::TOOLTIP_THUMB_W / aspect)
        .min(theme::TOOLTIP_THUMB_MAX_H)
        .min((bar_y - theme::TOOLTIP_GAP - text_block - pad - 8.0).max(0.0));
    let tw = (th * aspect).min(theme::TOOLTIP_THUMB_W);
    let image = with_thumb && th > 1.0 && tw > 1.0;
    let time_w = time_w.ceil() + 32.0;
    let (w, h) = if image {
        (
            (tw + 2.0 * pad).max(time_w).min(theme::TOOLTIP_MAX_W),
            pad + th + text_block,
        )
    } else if let Some(ch_w) = chapter_w {
        (
            (ch_w.ceil() + 24.0)
                .max(time_w)
                .min(theme::TOOLTIP_CAPTION_MAX_W),
            50.0,
        )
    } else {
        (time_w.min(theme::TOOLTIP_CAPTION_MAX_W), caption)
    };
    let max_x = (content_w - w - 8.0).max(8.0);
    let x = (anchor_x - w / 2.0).clamp(8.0, max_x);
    let y = (bar_y - theme::TOOLTIP_GAP - h).max(0.0);
    let line = |y: f32| Rect::new(x + 12.0, y, (w - 24.0).max(0.0), 20.0);
    let (chapter, time) = match (image, chapter_w) {
        (true, Some(_)) => (
            Some(Rect::new(x + (w - tw) / 2.0, y + pad + th + 4.0, tw, 20.0)),
            line(y + pad + th + 24.0),
        ),
        (false, Some(_)) => (Some(line(y + 5.0)), line(y + 25.0)),
        (_, None) => (
            None,
            Rect::new(x + 12.0, y + h - caption, (w - 24.0).max(0.0), caption),
        ),
    };
    TooltipGeom {
        body: Rect::new(x, y, w, h),
        image: image.then(|| Rect::new(x + (w - tw) / 2.0, y + pad, tw, th)),
        chapter,
        time,
        radius: theme::TOOLTIP_RADIUS.min(h / 2.0),
    }
}
