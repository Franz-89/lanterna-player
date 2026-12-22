//! Geometry of the audio window.

use super::*;

// ---------------------------------------------------------------------------------- audio window

/// Side of the square cover in the compact audio window, whose content area is `h` tall.
pub fn audio_cover_side(h: f32) -> f32 {
    (h - 2.0 * theme::AUDIO_PAD).max(0.0)
}

/// Width of the bar in the compact audio window (content area `w` x `h`): what the cover and the
/// three paddings leave.
pub fn audio_bar_width(w: f32, h: f32) -> f32 {
    (w - 3.0 * theme::AUDIO_PAD - audio_cover_side(h)).max(0.0)
}

/// The bar of the compact audio window in content coordinates: bottom right, one padding from
/// the edges.
pub fn audio_bar_rect(w: f32, h: f32) -> Rect {
    let bar_w = audio_bar_width(w, h);
    Rect::new(
        (w - theme::AUDIO_PAD - bar_w).round().max(0.0),
        (h - theme::AUDIO_PAD - theme::AUDIO_BAR_H).round(),
        bar_w,
        theme::AUDIO_BAR_H,
    )
}

/// Where the cover and the texts of an audio file sit, in content coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioGeometry {
    /// The block the cover and the texts live in.
    pub bounds: Rect,
    /// Block-local rectangles.
    pub cover: Rect,
    pub title: Rect,
    pub details: Option<Rect>,
    /// Full screen: the texts are centred under the cover.
    pub centered: bool,
}

/// Cover, title and details for a content area `w` x `h`. `compact` is the small window (cover at
/// the left, texts above the bar); otherwise the full-screen view (big cover centred, texts under
/// it, above the bar). `details` tells whether there is a second line.
pub fn audio_geometry(w: f32, h: f32, compact: bool, details: bool) -> AudioGeometry {
    let pad = theme::AUDIO_PAD;
    let title_h = 26.0;
    let details_h = 20.0;
    if compact {
        let side = audio_cover_side(h);
        let bounds = Rect::new(pad, pad, (w - 2.0 * pad).max(0.0), side);
        let x = side + pad;
        let text_w = (bounds.w - x).max(0.0);
        return AudioGeometry {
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
    AudioGeometry {
        bounds: Rect::new((w - width) / 2.0, y, width, height),
        cover: Rect::new((width - side) / 2.0, 0.0, side, side),
        title: Rect::new(0.0, title_y, width, title_h),
        details: details.then_some(Rect::new(0.0, title_y + title_h, width, details_h)),
        centered: true,
    }
}
