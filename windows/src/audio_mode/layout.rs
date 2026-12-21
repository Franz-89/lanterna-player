//! Cover and metadata geometry shared by the compositor and UI Automation.

use crate::draw::ThumbBitmap;
use crate::draw::gfx::{Canvas, Result};
use crate::empty_state::empty;
use crate::platform::util::Rect;
use crate::theme;

pub(crate) fn cover_side(client_h: f32) -> f32 {
    (client_h - 2.0 * theme::AUDIO_PAD).max(0.0)
}

pub(crate) fn bar_width(client_w: f32, client_h: f32) -> f32 {
    (client_w - 3.0 * theme::AUDIO_PAD - cover_side(client_h)).max(0.0)
}

pub(crate) struct Layout {
    pub bounds: Rect,
    pub cover: Rect,
    pub title: Rect,
    pub details: Option<Rect>,
    centered: bool,
}

impl Layout {
    pub fn new((w, h): (f32, f32), compact: bool, details: bool) -> Self {
        let pad = theme::AUDIO_PAD;
        let title_h = 26.0;
        let details_h = 20.0;
        if compact {
            let side = cover_side(h);
            let bounds = Rect::new(pad, pad, (w - 2.0 * pad).max(0.0), side);
            let x = side + pad;
            let text_w = (bounds.w - x).max(0.0);
            return Self {
                bounds,
                cover: Rect::new(0.0, 0.0, side, side),
                title: Rect::new(
                    x,
                    if details { 6.0 } else { 6.0 + details_h / 2.0 },
                    text_w,
                    title_h,
                ),
                details: details.then_some(Rect::new(x, 6.0 + title_h, text_w, details_h)),
                centered: false,
            };
        }
        let side = w.min(h) * theme::AUDIO_COVER_FRACTION;
        let width = (w - 2.0 * pad).clamp(side, side.max(560.0));
        let title_y = side + 12.0;
        let height = title_y + title_h + if details { details_h } else { 0.0 };
        let bottom = h - theme::BAR_H - 2.0 * theme::BAR_MARGIN;
        let y = ((h - side) / 2.0).min(bottom - height).max(0.0);
        Self {
            bounds: Rect::new((w - width) / 2.0, y, width, height),
            cover: Rect::new((width - side) / 2.0, 0.0, side, side),
            title: Rect::new(0.0, title_y, width, title_h),
            details: details.then_some(Rect::new(0.0, title_y + title_h, width, details_h)),
            centered: true,
        }
    }

    pub fn draw(
        &self,
        c: &Canvas,
        art: Option<&ThumbBitmap>,
        title: &str,
        details: &str,
    ) -> Result<()> {
        let cover = self.cover;
        let radius = theme::AUDIO_COVER_RADIUS.min(cover.w / 2.0);
        if let Some(art) = art {
            c.draw_bitmap_rounded(&art.bitmap, art.w as f32, art.h as f32, cover, radius)?;
        } else {
            c.fill_rrect(cover, radius, theme::FLOATING_GLASS);
            c.wash(cover, radius, theme::GLASS_LIGHT)?;
            let (x, y) = cover.center();
            c.push_clip(cover.inflate(-2.0, -2.0));
            let result = empty::draw_lantern(c, x, y, (cover.w / 180.0).min(1.7));
            c.pop_clip();
            result?;
        }
        c.stroke_rrect(cover, radius, c.hairline(), theme::BUTTON_BORDER);

        let text_rect = |text, mut r: Rect, font| {
            if self.centered {
                let width = (c.fonts.measure(text, font).ceil() + 2.0).min(r.w);
                r.x += (r.w - width) / 2.0;
                r.w = width;
            }
            r
        };
        c.text(
            title,
            text_rect(title, self.title, &c.fonts.title),
            &c.fonts.title,
            theme::TEXT,
        );
        if let Some(r) = self.details {
            c.text(
                details,
                text_rect(details, r, &c.fonts.note),
                &c.fonts.note,
                theme::TEXT_DIM,
            );
        }
        Ok(())
    }
}
