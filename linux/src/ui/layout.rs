//! Pure layout maths of the controls: rectangles, the responsive bottom bar, hit testing and the
//! slider geometry. Mirrors windows/src/ui/bottom_bar.rs and widgets.rs; no GTK in here, so it is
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
    Fullscreen,
}

/// Which control sits where, for a bar `width` wide; panel-local rectangles. The least important
/// elements go first when the bar narrows: the volume slider, then previous / next / mute, then the
/// times.
pub fn compute_layout(width: f32) -> Vec<(WidgetId, Rect)> {
    use theme::*;
    let cy = BAR_H / 2.0;
    let btn = |x: f32, w: f32, h: f32| Rect::new(x, cy - h / 2.0, w, h);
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

/// Width of the bar for a window `client_w` wide.
pub fn bar_width(client_w: f32) -> f32 {
    (client_w - 2.0 * theme::BAR_MARGIN).clamp(0.0, theme::BAR_MAX_W)
}

/// Width of the video area left of the side panel while it is open (`panel_t` is 1) or sliding:
/// the bar, the tooltip and the centred feedback lay out within it.
pub fn content_width(client_w: f32, panel_t: f32) -> f32 {
    (client_w - (theme::SETTINGS_W + theme::SETTINGS_INSET) * panel_t.clamp(0.0, 1.0)).max(0.0)
}

/// Width of the bar with the side panel at `panel_t`: it shrinks to the room left, but never below
/// what the window itself could hold of the minimum.
pub fn bar_width_with_panel(client_w: f32, panel_t: f32) -> f32 {
    let width = bar_width(content_width(client_w, panel_t));
    if panel_t > 0.0 {
        width.max(theme::BAR_MIN_W.min(bar_width(client_w)))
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
pub fn panel_rect(client_w: f32, client_h: f32, top: f32) -> Rect {
    let inset = theme::SETTINGS_INSET;
    Rect::new(
        client_w - theme::SETTINGS_W - inset,
        top + inset,
        theme::SETTINGS_W,
        (client_h - top - 2.0 * inset).max(0.0),
    )
}

/// The bar in window coordinates, without the slide of its fade.
pub fn bar_rect(client_w: f32, client_h: f32, panel_t: f32) -> Rect {
    let w = bar_width_with_panel(client_w, panel_t);
    let content = content_width(client_w, panel_t);
    Rect::new(
        ((content - w) / 2.0).round().max(0.0),
        (client_h - theme::BAR_MARGIN - theme::BAR_H).round(),
        w,
        theme::BAR_H,
    )
}

/// Strip at the bottom of the window, in physical pixels, that subtitles must stay above while the
/// bar is `controls_t` shown: the bar, its margin and a small gap, scaled by the fade so the
/// subtitles move with it. `None` when the bar is gone.
pub fn subtitle_inset_px(controls_t: f32, scale: f32) -> Option<u32> {
    let logical = theme::BAR_H + theme::BAR_MARGIN + theme::SUBTITLE_BAR_GAP;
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
mod tests {
    use super::*;

    fn rect_of(l: &[(WidgetId, Rect)], id: WidgetId) -> Option<Rect> {
        l.iter().find(|(i, _)| *i == id).map(|(_, r)| *r)
    }

    #[test]
    fn layout_fits_and_does_not_overlap_at_every_width() {
        for width in (theme::BAR_MIN_W as i32..=960).step_by(4) {
            let width = width as f32;
            let l = compute_layout(width);
            let mut ordered: Vec<_> = l.iter().collect();
            ordered.sort_by(|a, b| a.1.x.partial_cmp(&b.1.x).unwrap());
            let mut prev_right = 0.0f32;
            for (id, r) in &ordered {
                assert!(r.x >= prev_right - 0.01, "{id:?} overlaps at width {width}");
                assert!(
                    r.right() <= width + 0.01,
                    "{id:?} exceeds the bar at width {width}"
                );
                prev_right = r.right();
            }
            assert!(rect_of(&l, WidgetId::Seek).unwrap().w >= 20.0);
            for id in [
                WidgetId::PlayPause,
                WidgetId::Subtitles,
                WidgetId::Fullscreen,
            ] {
                assert!(rect_of(&l, id).is_some(), "{id:?} dropped at width {width}");
            }
        }
    }

    #[test]
    fn responsive_breakpoints_shed_controls_in_order() {
        let has = |w: f32, id| rect_of(&compute_layout(w), id).is_some();
        // Full: everything.
        assert!(has(960.0, WidgetId::Volume) && has(640.0, WidgetId::Volume));
        // Under 640: no volume slider, but mute, skip and times stay.
        assert!(
            !has(639.0, WidgetId::Volume)
                && has(639.0, WidgetId::Mute)
                && has(639.0, WidgetId::Previous)
        );
        assert!(has(432.0, WidgetId::Mute) && has(432.0, WidgetId::Elapsed));
        // Under 432: no previous / next / mute.
        assert!(
            !has(431.0, WidgetId::Previous)
                && !has(431.0, WidgetId::Next)
                && !has(431.0, WidgetId::Mute)
        );
        assert!(has(308.0, WidgetId::Elapsed) && has(308.0, WidgetId::Total));
        // Under 308: no times either.
        assert!(!has(307.0, WidgetId::Elapsed) && !has(307.0, WidgetId::Total));
        assert!(has(176.0, WidgetId::Seek));
    }

    #[test]
    fn width_is_capped_and_margined() {
        assert_eq!(bar_width(2000.0), 960.0);
        assert_eq!(bar_width(500.0), 468.0);
        assert_eq!(bar_width(10.0), 0.0);
        let r = bar_rect(1280.0, 720.0, 0.0);
        assert_eq!((r.x, r.y, r.w, r.h), (160.0, 644.0, 960.0, 60.0));
    }

    #[test]
    fn the_side_panel_takes_room_from_the_bar() {
        assert_eq!(content_width(1280.0, 0.0), 1280.0);
        assert_eq!(content_width(1280.0, 1.0), 1280.0 - 372.0);
        assert_eq!(content_width(100.0, 1.0), 0.0);
        let open = bar_rect(1280.0, 720.0, 1.0);
        assert_eq!(
            open.w,
            908.0 - 32.0,
            "the bar fits the room left of the panel"
        );
        assert_eq!(open.x, 16.0);
        assert_eq!(bar_rect(1280.0, 720.0, 0.0).w, 960.0);
        // A small window keeps a usable bar even with the panel over most of it.
        assert_eq!(bar_rect(400.0, 300.0, 1.0).w, theme::BAR_MIN_W);
    }

    #[test]
    fn subtitles_lift_by_the_bar_footprint_and_follow_its_fade() {
        assert_eq!(subtitle_inset_px(1.0, 1.0), Some(84));
        assert_eq!(subtitle_inset_px(1.0, 2.0), Some(168));
        assert_eq!(subtitle_inset_px(0.5, 1.0), Some(42));
        assert_eq!(subtitle_inset_px(0.0, 2.0), None);
        assert_eq!(
            subtitle_inset_px(0.004, 1.0),
            None,
            "less than a pixel is nothing"
        );
    }

    #[test]
    fn many_fade_steps_give_few_subtitle_positions() {
        let steps: std::collections::BTreeSet<i64> = (0..=240)
            .map(|i| sub_pos_for_inset(subtitle_inset_px(i as f32 / 240.0, 1.0), 720))
            .collect();
        assert!(steps.len() <= 12, "{steps:?}");
        assert_eq!(sub_pos_for_inset(None, 720), 100);
        assert_eq!(sub_pos_for_inset(Some(84), 720), 91);
    }

    #[test]
    fn slider_has_a_taller_hit_target_and_maps_fractions() {
        let seek = Rect::new(100.0, 26.0, 400.0, 4.0);
        assert!(hit_rect(WidgetId::Seek, seek).contains(300.0, 15.0));
        assert!(!hit_rect(WidgetId::Seek, seek).contains(300.0, 50.0));
        assert!(hit_rect(WidgetId::Seek, seek).contains(95.0, 28.0));
        assert_eq!(fraction_at(seek, 100.0), 0.0);
        assert_eq!(fraction_at(seek, 300.0), 0.5);
        assert_eq!(fraction_at(seek, 900.0), 1.0);
        assert_eq!(fraction_at(seek, -5.0), 0.0);
    }

    #[test]
    fn tooltip_stays_inside_the_window() {
        let (bar_y, w) = (600.0, 1000.0);
        let mid = tooltip_geometry(500.0, bar_y, w, 80.0, 16.0 / 9.0, true);
        assert_eq!(mid.body.center().0, 500.0);
        assert!(mid.image.is_some());
        assert!(mid.body.bottom() <= bar_y - theme::TOOLTIP_GAP + 0.01);
        let left = tooltip_geometry(2.0, bar_y, w, 80.0, 16.0 / 9.0, true);
        assert_eq!(left.body.x, 8.0);
        let right = tooltip_geometry(999.0, bar_y, w, 80.0, 16.0 / 9.0, true);
        assert_eq!(right.body.right(), w - 8.0);
        // The picture lies inside the body.
        let img = right.image.unwrap();
        assert!(img.x >= right.body.x && img.right() <= right.body.right());
    }

    #[test]
    fn tooltip_without_picture_or_room() {
        let t = tooltip_geometry(300.0, 400.0, 800.0, 90.0, 16.0 / 9.0, false);
        assert!(t.image.is_none());
        assert_eq!(t.body.h, theme::TOOLTIP_CAPTION_H);
        // A window too short for a picture above the bar: time only.
        let s = tooltip_geometry(300.0, 50.0, 800.0, 90.0, 16.0 / 9.0, true);
        assert!(s.image.is_none());
        assert!(s.body.y >= 0.0);
        // A narrow window never pushes the tooltip off the left edge.
        let n = tooltip_geometry(50.0, 400.0, 200.0, 90.0, 16.0 / 9.0, true);
        assert!(n.body.x >= 8.0);
        // A portrait video keeps its shape inside the maximum height.
        let p = tooltip_geometry(300.0, 600.0, 800.0, 90.0, 9.0 / 16.0, true)
            .image
            .unwrap();
        assert!(p.h <= theme::TOOLTIP_THUMB_MAX_H && (p.w / p.h - 9.0 / 16.0).abs() < 0.01);
    }

    #[test]
    fn chapter_segments() {
        assert_eq!(track_segments(&[]), vec![(0.0, 1.0)]);
        assert_eq!(
            track_segments(&[0.0, 0.5, 0.5, 1.0, 2.0]),
            vec![(0.0, 0.5), (0.5, 1.0)]
        );
        assert_eq!(
            track_segments(&[0.75, 0.25]),
            vec![(0.0, 0.25), (0.25, 0.75), (0.75, 1.0)]
        );
    }

    #[test]
    fn osd_pill_hugs_the_text_within_limits() {
        assert_eq!(osd_width(100.2, 1280.0), 101.0 + 44.0);
        assert_eq!(osd_width(900.0, 1280.0), 520.0);
        assert_eq!(osd_width(900.0, 300.0), 284.0);
    }

    #[test]
    fn settle_overshoots_a_little_and_ends_at_one() {
        assert_eq!(settle(0.0), 0.0);
        assert_eq!(settle(1.0), 1.0);
        assert!(settle(0.95) > 1.0);
        assert!((0..=100).all(|i| settle(i as f32 / 100.0) <= 1.025));
    }
}
