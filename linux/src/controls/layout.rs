//! Pure layout maths of the controls: rectangles, the responsive bottom bar, hit testing and the
//! slider geometry. Mirrors windows/src/controls/bottom_bar.rs and widgets.rs; no GTK in here, so it is
//! unit tested. All values are logical pixels.

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn inflate(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(
            self.x - dx,
            self.y - dy,
            self.w + 2.0 * dx,
            self.h + 2.0 * dy,
        )
    }
}

/// Identifies a control of the bottom bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WidgetId {
    Previous,
    PlayPause,
    Next,
    Elapsed,
    Seek,
    Total,
    Mute,
    Volume,
    Subtitles,
    /// Cast to a TV: shown only while a TV is known, on the full bar.
    Cast,
    Fullscreen,
    /// Picture-in-Picture: back to the normal window.
    Restore,
    /// Picture-in-Picture: close the window.
    Close,
}

/// Which control sits where, for a bar `width` wide; panel-local rectangles. The least important
/// elements go first when the bar narrows: the volume slider, then previous / next / mute, then the
/// times.
///
/// In Picture-in-Picture (`pip`) the bar only has restore, play / pause and close.
#[cfg(test)]
pub fn compute_layout(width: f32, pip: bool) -> Vec<(WidgetId, Rect)> {
    compute_layout_with(width, pip, false)
}

/// Like [`compute_layout`]; `cast` adds the cast button (full bar only, never at the cost of the
/// seek bar: it needs a button of room more than the narrow layout does).
pub fn compute_layout_with(width: f32, pip: bool, cast: bool) -> Vec<(WidgetId, Rect)> {
    use theme::*;
    let cy = bar_height(pip) / 2.0;
    let btn = |x: f32, w: f32, h: f32| Rect::new(x, cy - h / 2.0, w, h);
    if pip {
        return vec![
            (WidgetId::Restore, btn(6.0, BUTTON_SIZE, BUTTON_SIZE)),
            (
                WidgetId::PlayPause,
                btn((width - PLAY_SIZE) / 2.0, PLAY_SIZE, PLAY_SIZE),
            ),
            (
                WidgetId::Close,
                btn(width - 6.0 - BUTTON_SIZE, BUTTON_SIZE, BUTTON_SIZE),
            ),
        ];
    }
    let show_volume = width >= BAR_COMPACT_W;
    let show_skip = width >= BAR_NARROW_W;
    let show_times = width >= BAR_TINY_W;
    let mut out = Vec::new();
    let mut x = BAR_PAD;
    if show_skip {
        out.push((WidgetId::Previous, btn(x, BUTTON_SIZE, BUTTON_SIZE)));
        x += BUTTON_SIZE + BAR_GAP;
    }
    out.push((WidgetId::PlayPause, btn(x, PLAY_SIZE, PLAY_SIZE)));
    x += PLAY_SIZE;
    if show_skip {
        x += BAR_GAP;
        out.push((WidgetId::Next, btn(x, BUTTON_SIZE, BUTTON_SIZE)));
        x += BUTTON_SIZE;
    }
    x += 8.0;
    if show_times {
        out.push((WidgetId::Elapsed, btn(x, TIME_W, 24.0)));
        x += TIME_W + 8.0;
    }
    let seek_x = x;

    let mut rx = width - BAR_PAD;
    rx -= BUTTON_SIZE;
    out.push((WidgetId::Fullscreen, btn(rx, BUTTON_SIZE, BUTTON_SIZE)));
    rx -= BAR_GAP + BUTTON_SIZE;
    out.push((WidgetId::Subtitles, btn(rx, BUTTON_SIZE, BUTTON_SIZE)));
    if cast && width >= BAR_NARROW_W + BUTTON_SIZE + BAR_GAP {
        rx -= BAR_GAP + BUTTON_SIZE;
        out.push((WidgetId::Cast, btn(rx, BUTTON_SIZE, BUTTON_SIZE)));
    }
    if show_volume {
        rx -= 8.0 + VOLUME_W;
        out.push((
            WidgetId::Volume,
            Rect::new(rx, cy - VOLUME_TRACK_H / 2.0, VOLUME_W, VOLUME_TRACK_H),
        ));
    }
    if show_skip {
        rx -= 8.0 + BUTTON_SIZE;
        out.push((WidgetId::Mute, btn(rx, BUTTON_SIZE, BUTTON_SIZE)));
    }
    if show_times {
        rx -= 8.0 + TOTAL_W;
        out.push((WidgetId::Total, btn(rx, TOTAL_W, 24.0)));
    }
    let seek_w = (rx - 8.0 - seek_x).max(20.0);
    out.push((
        WidgetId::Seek,
        Rect::new(seek_x, cy - SEEK_TRACK_H / 2.0, seek_w, SEEK_TRACK_H),
    ));
    out
}

/// Height of the bar, `pip` for the compact one of Picture-in-Picture.
pub fn bar_height(pip: bool) -> f32 {
    if pip { theme::PIP_BAR_H } else { theme::BAR_H }
}

/// Distance from the bar to the bottom and side edges of the window.
pub fn bar_margin(pip: bool) -> f32 {
    if pip {
        theme::PIP_BAR_MARGIN
    } else {
        theme::BAR_MARGIN
    }
}

/// Width of the bar for a window `client_w` wide.
pub fn bar_width(client_w: f32, pip: bool) -> f32 {
    let max = if pip {
        theme::PIP_BAR_MAX_W
    } else {
        theme::BAR_MAX_W
    };
    (client_w - 2.0 * bar_margin(pip)).clamp(0.0, max)
}

/// Width of the video area left of the side panel while it is open (`panel_t` is 1) or sliding:
/// the bar, the tooltip and the centred feedback lay out within it.
pub fn content_width(client_w: f32, panel_t: f32) -> f32 {
    (client_w - (theme::SETTINGS_W + theme::SETTINGS_INSET) * panel_t.clamp(0.0, 1.0)).max(0.0)
}

/// Width of the bar with the side panel at `panel_t`: it shrinks to the room left, but never below
/// what the window itself could hold of the minimum.
pub fn bar_width_with_panel(client_w: f32, panel_t: f32, pip: bool) -> f32 {
    let width = bar_width(content_width(client_w, panel_t), pip);
    if panel_t > 0.0 {
        width.max(theme::BAR_MIN_W.min(bar_width(client_w, pip)))
    } else {
        width
    }
}

/// mpv's default `sub-pos`: subtitles at the very bottom.
pub const SUB_POS_DEFAULT: i64 = 100;

/// The `sub-pos` the core sets for an inset (same arithmetic as the core's
/// `subtitle_pos_for_inset`, margin of 22 px at 720 p): lets the controls send only when the
/// player would actually move the subtitles.
pub fn sub_pos_for_inset(inset_px: Option<u32>, window_height_px: u32) -> i64 {
    let Some(inset) = inset_px.filter(|_| window_height_px > 0) else {
        return SUB_POS_DEFAULT;
    };
    let h = f64::from(window_height_px);
    let raise = f64::from(inset) - 22.0 * h / 720.0;
    if raise <= 0.0 {
        return SUB_POS_DEFAULT;
    }
    (100.0 - (raise * 100.0 / h).ceil()).clamp(0.0, 100.0) as i64
}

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

/// The bar in window coordinates, without the slide of its fade.
pub fn bar_rect(client_w: f32, client_h: f32, panel_t: f32, pip: bool) -> Rect {
    let w = bar_width_with_panel(client_w, panel_t, pip);
    let content = content_width(client_w, panel_t);
    Rect::new(
        ((content - w) / 2.0).round().max(0.0),
        (client_h - bar_margin(pip) - bar_height(pip)).round(),
        w,
        bar_height(pip),
    )
}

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

/// Controls of the compact audio window, panel-local, for a bar `width` wide: the seek row on top
/// (elapsed time, track, total), then previous, play / pause, next on the left and mute and
/// volume on the right. Same numbers as the Windows app.
pub fn compute_audio_layout(width: f32) -> Vec<(WidgetId, Rect)> {
    use theme::*;
    let time_y = 14.0;
    let controls_y = 46.0;
    let button = |x: f32, side: f32| Rect::new(x, controls_y - side / 2.0, side, side);
    let small = 28.0;
    let play = 36.0;
    let pad = 8.0;
    let elapsed = Rect::new(pad, time_y - 10.0, 47.0, 20.0);
    let total = Rect::new(width - pad - 54.0, time_y - 10.0, 54.0, 20.0);
    let seek_x = elapsed.right() + 8.0;
    let vol_w = (width - 148.0).clamp(34.0, VOLUME_W);
    let vol_x = width - pad - vol_w;
    vec![
        (WidgetId::Elapsed, elapsed),
        (
            WidgetId::Seek,
            Rect::new(
                seek_x,
                time_y - SEEK_TRACK_H / 2.0,
                (total.x - seek_x - 8.0).max(1.0),
                SEEK_TRACK_H,
            ),
        ),
        (WidgetId::Total, total),
        (WidgetId::Previous, button(pad, small)),
        (WidgetId::PlayPause, button(pad + small, play)),
        (WidgetId::Next, button(pad + small + play, small)),
        (WidgetId::Mute, button(vol_x - small - 6.0, small)),
        (
            WidgetId::Volume,
            Rect::new(
                vol_x,
                controls_y - VOLUME_TRACK_H / 2.0,
                vol_w,
                VOLUME_TRACK_H,
            ),
        ),
    ]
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

/// Strip at the bottom of the window, in physical pixels, that subtitles must stay above while the
/// bar is `controls_t` shown: the bar, its margin and a small gap, scaled by the fade so the
/// subtitles move with it. `None` when the bar is gone.
pub fn subtitle_inset_px(controls_t: f32, scale: f32, pip: bool) -> Option<u32> {
    let logical = bar_height(pip) + bar_margin(pip) + theme::SUBTITLE_BAR_GAP;
    let px = (logical * controls_t.clamp(0.0, 1.0) * scale.max(1.0)).round();
    (px >= 1.0).then_some(px as u32)
}

/// Whether a control is a slider, a label or a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Button,
    Label,
    Slider,
}

pub fn shape_of(id: WidgetId) -> Shape {
    match id {
        WidgetId::Seek | WidgetId::Volume => Shape::Slider,
        WidgetId::Elapsed | WidgetId::Total => Shape::Label,
        _ => Shape::Button,
    }
}

/// Area that reacts to the pointer; sliders get a taller and wider target than their track.
pub fn hit_rect(id: WidgetId, r: Rect) -> Rect {
    if shape_of(id) == Shape::Slider {
        let (_, cy) = r.center();
        Rect::new(
            r.x - 6.0,
            cy - theme::SLIDER_HIT_H / 2.0,
            r.w + 12.0,
            theme::SLIDER_HIT_H,
        )
    } else {
        r
    }
}

/// Where the seek tooltip goes: its glass body, the picture inside and the caption line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TooltipGeom {
    pub body: Rect,
    pub image: Option<Rect>,
    pub caption: Rect,
    /// Corner radius of the body.
    pub radius: f32,
}

/// Places the tooltip above the bar, centred on the pointer and kept inside the window (8 px from
/// each edge). The picture shrinks when the window is too short to hold it above the bar.
pub fn tooltip_geometry(
    anchor_x: f32,
    bar_y: f32,
    content_w: f32,
    text_w: f32,
    aspect: f32,
    with_thumb: bool,
) -> TooltipGeom {
    let (pad, caption) = (theme::TOOLTIP_PAD, theme::TOOLTIP_CAPTION_H);
    let aspect = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        16.0 / 9.0
    };
    let th = (theme::TOOLTIP_THUMB_W / aspect)
        .min(theme::TOOLTIP_THUMB_MAX_H)
        .min((bar_y - theme::TOOLTIP_GAP - caption - pad - 8.0).max(0.0));
    let tw = (th * aspect).min(theme::TOOLTIP_THUMB_W);
    let image = with_thumb && th > 1.0 && tw > 1.0;
    let text = text_w.ceil() + 32.0;
    let w = if image {
        (tw + 2.0 * pad).max(text)
    } else {
        text
    }
    .min(theme::TOOLTIP_MAX_W);
    let h = if image { pad + th + caption } else { caption };
    let max_x = (content_w - w - 8.0).max(8.0);
    let x = (anchor_x - w / 2.0).clamp(8.0, max_x);
    let y = (bar_y - theme::TOOLTIP_GAP - h).max(0.0);
    let body = Rect::new(x, y, w, h);
    TooltipGeom {
        body,
        image: image.then(|| Rect::new(x + (w - tw) / 2.0, y + pad, tw, th)),
        caption: Rect::new(x + 12.0, y + h - caption, (w - 24.0).max(0.0), caption),
        radius: theme::TOOLTIP_RADIUS.min(h / 2.0),
    }
}

/// Maps an x coordinate to 0..1 along a slider track.
pub fn fraction_at(track: Rect, x: f32) -> f32 {
    if track.w <= 0.0 {
        0.0
    } else {
        ((x - track.x) / track.w).clamp(0.0, 1.0)
    }
}

/// Segments of a slider track split at chapter ticks, as `(start, end)` fractions. Ticks outside
/// (0, 1) and duplicates are ignored.
pub fn track_segments(ticks: &[f32]) -> Vec<(f32, f32)> {
    let mut cuts: Vec<f32> = ticks
        .iter()
        .copied()
        .filter(|t| *t > 0.001 && *t < 0.999)
        .collect();
    cuts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    cuts.dedup_by(|a, b| (*a - *b).abs() < 0.001);
    let mut out = Vec::with_capacity(cuts.len() + 1);
    let mut start = 0.0;
    for c in cuts {
        out.push((start, c));
        start = c;
    }
    out.push((start, 1.0));
    out
}

/// Width of the OSD pill for a text `text_w` wide in a window `client_w` wide.
pub fn osd_width(text_w: f32, client_w: f32) -> f32 {
    (text_w.ceil() + 2.0 * theme::OSD_PAD_X + 4.0)
        .min(theme::OSD_W)
        .min(client_w - 16.0)
        .max(1.0)
}

/// Ease-out with a short, damped return, for movement (never for opacity).
pub fn settle(progress: f32) -> f32 {
    let p = progress.clamp(0.0, 1.0);
    p + 1.55 * p.powi(3) * (1.0 - p)
}

#[cfg(test)]
mod tests;
