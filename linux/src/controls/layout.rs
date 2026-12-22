//! Pure layout maths of what is around the bottom bar: the side and gear panels, the audio window, the strip
//! kept free for subtitles, the message pill. The bar itself is laid out by core ([`lanterna_core::controls`]).
//! No GTK in here, so it is unit tested. All values are logical pixels.

use crate::theme;

mod audio;

pub use audio::*;
pub use lanterna_core::controls::{BarMode, BarSpace, Rect, WidgetId, fraction_at, track_segments};
pub use lanterna_core::panels::gear::{gear_max_height, gear_rect};

/// From the bottom of the window to a little above the bar: the strip subtitles must stay out of.
pub fn bar_strip(pip: bool) -> f32 {
    let mode = if pip { BarMode::Pip } else { BarMode::Timeline };
    mode.height() + mode.margin() + theme::SUBTITLE_BAR_GAP
}

/// Width of the video area left of the side panel while it is open (`panel_t` is 1) or sliding:
/// the bar, the tooltip and the centred feedback lay out within it.
pub fn content_width(client_w: f32, panel_t: f32) -> f32 {
    (client_w - (theme::SETTINGS_W + theme::SETTINGS_INSET) * panel_t.clamp(0.0, 1.0)).max(0.0)
}

/// mpv's default `sub-pos`: subtitles at the very bottom.
pub const SUB_POS_DEFAULT: i64 = 100;

/// Where the side panel sits when fully shown: on the right edge, `top` below the window top (the
/// header bar, when it is on screen), `SETTINGS_INSET` from the edges.
pub fn panel_rect(client_w: f32, client_h: f32, top: f32, panel_w: f32) -> Rect {
    let inset = theme::SETTINGS_INSET;
    Rect::new(
        client_w - panel_w - inset,
        top + inset,
        panel_w,
        (client_h - top - 2.0 * inset).max(0.0),
    )
}

/// Strip at the bottom of the window, in physical pixels, that subtitles must stay above while the
/// bar is `controls_t` shown: the bar, its margin and a small gap, scaled by the fade so the
/// subtitles move with it. `None` when the bar is gone.
pub fn subtitle_inset_px(controls_t: f32, scale: f32, pip: bool) -> Option<u32> {
    let px = (bar_strip(pip) * controls_t.clamp(0.0, 1.0) * scale.max(1.0)).round();
    (px >= 1.0).then_some(px as u32)
}

/// Width of the OSD pill for a text `text_w` wide in a window `client_w` wide.
pub fn osd_width(text_w: f32, client_w: f32) -> f32 {
    (text_w.ceil() + 2.0 * theme::OSD_PAD_X + 4.0)
        .min(theme::OSD_W)
        .min(client_w - 16.0)
        .max(1.0)
}

pub use lanterna_core::common::motion::settle;

#[cfg(test)]
mod tests;
