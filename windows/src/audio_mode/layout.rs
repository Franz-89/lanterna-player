//! Drawing of the cover and metadata of an audio file; core places them (`audio_window::layout`), for the
//! compositor and UI Automation alike.

use crate::draw::ThumbBitmap;
use crate::draw::gfx::{Canvas, Result};
use crate::empty_state::empty;
use crate::platform::util::Rect;
use crate::theme;
use lanterna_core::common::audio_window::AudioLayout;

pub(crate) fn draw(
    layout: &AudioLayout,
    c: &Canvas,
    art: Option<&ThumbBitmap>,
    title: &str,
    details: &str,
) -> Result<()> {
    let cover = layout.cover;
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
        if layout.centered {
            let width = (c.fonts.measure(text, font).ceil() + 2.0).min(r.w);
            r.x += (r.w - width) / 2.0;
            r.w = width;
        }
        r
    };
    c.text(
        title,
        text_rect(title, layout.title, &c.fonts.title),
        &c.fonts.title,
        theme::TEXT,
    );
    if let Some(r) = layout.details {
        c.text(
            details,
            text_rect(details, r, &c.fonts.note),
            &c.fonts.note,
            theme::TEXT_DIM,
        );
    }
    Ok(())
}
