//! The bar of a picture.

use super::*;

/// Which optional parts of the picture bar are shown.
#[derive(Clone, Copy)]
struct Shown {
    skip: bool,
    elapsed: bool,
    total: bool,
    zoom: bool,
    rotate: bool,
    info: bool,
    motion: bool,
}

/// The bar of a picture, left to right: previous, next, play / pause (animations), the elapsed
/// time, the seek bar and the total time (animations with a length), then zoom, rotate, motion
/// (photos with a clip), slideshow, information, settings and full screen. When the bar narrows
/// the optional controls go in a fixed order: total time, elapsed time, information, motion,
/// rotate, zoom, previous and next together.
pub(super) fn compute_image_layout(p: &LayoutParams) -> (f32, Vec<(WidgetId, Rect)>) {
    use theme::*;
    let cy = p.mode.height() / 2.0;
    let pad = BAR_PAD;
    let btn_s = BUTTON_SIZE;
    let play_s = PLAY_SIZE;
    let btn_gap = BAR_BUTTON_GAP;
    let group_gap = 8.0;
    let seek_gap = pad + BAR_KNOB_HOVER_R;
    let elapsed_w = p.elapsed_w.max(36.0);
    let total_w = p.total_w.max(40.0);

    let mut shown = Shown {
        skip: true,
        elapsed: p.timeline,
        total: p.timeline,
        zoom: true,
        rotate: true,
        info: true,
        motion: p.motion,
    };

    let left_width = |skip: bool| -> f32 {
        let mut w = 0.0;
        if skip {
            w += btn_s + btn_gap + btn_s;
        }
        if p.play_pause {
            if skip {
                w += btn_gap;
            }
            w += play_s;
        }
        w
    };
    let right_width = |s: Shown| -> f32 {
        let count = 3
            + usize::from(s.zoom)
            + usize::from(s.rotate)
            + usize::from(s.info)
            + usize::from(s.motion);
        count as f32 * btn_s + (count - 1) as f32 * btn_gap
    };
    let required = |s: Shown| -> f32 {
        let lw = left_width(s.skip);
        let rw = right_width(s);
        if p.timeline {
            let before_seek = lw
                + if s.elapsed {
                    (if lw > 0.0 { group_gap } else { 0.0 }) + elapsed_w
                } else {
                    0.0
                };
            let after_seek = if s.total {
                seek_gap + total_w + group_gap + rw + pad
            } else {
                seek_gap + rw + pad
            };
            let before_gap = if before_seek > 0.0 {
                seek_gap
            } else {
                BAR_KNOB_HOVER_R
            };
            pad + before_seek + before_gap + SEEK_MIN_W + after_seek
        } else {
            let mid_gap = if lw > 0.0 { group_gap } else { 0.0 };
            pad + lw + mid_gap + rw + pad
        }
    };
    let fits = |s: Shown| -> bool { required(s) <= p.width + 0.01 };

    if shown.total && !fits(shown) {
        shown.total = false;
    }
    if shown.elapsed && !fits(shown) {
        shown.elapsed = false;
    }
    if shown.info && !fits(shown) {
        shown.info = false;
    }
    if shown.motion && !fits(shown) {
        shown.motion = false;
    }
    if shown.rotate && !fits(shown) {
        shown.rotate = false;
    }
    if shown.zoom && !fits(shown) {
        shown.zoom = false;
    }
    if shown.skip && !fits(shown) {
        shown.skip = false;
    }

    let bar_w = if p.timeline {
        p.width
    } else {
        required(shown).min(p.width)
    };

    let box_at = |x: f32, side: f32| Rect::new(x, cy - side / 2.0, side, side);
    // The right-hand buttons, left to right, from `start`.
    let right_buttons = |start: f32, out: &mut Vec<(WidgetId, Rect)>| {
        let ids = [
            (shown.zoom, WidgetId::Zoom),
            (shown.rotate, WidgetId::Rotate),
            (shown.motion, WidgetId::Motion),
            (true, WidgetId::Slideshow),
            (shown.info, WidgetId::Info),
            (true, WidgetId::Settings),
            (true, WidgetId::Fullscreen),
        ];
        let mut at = start;
        for (_, id) in ids.into_iter().filter(|(on, _)| *on) {
            out.push((id, box_at(at, btn_s)));
            at += btn_s + btn_gap;
        }
    };
    let mut out = Vec::new();
    let mut x = pad;
    let mut left_any = false;
    if shown.skip {
        out.push((WidgetId::Previous, box_at(x, btn_s)));
        x += btn_s + btn_gap;
        out.push((WidgetId::Next, box_at(x, btn_s)));
        x += btn_s;
        left_any = true;
    }
    if p.play_pause {
        if left_any {
            x += btn_gap;
        }
        out.push((WidgetId::PlayPause, box_at(x, play_s)));
        x += play_s;
        left_any = true;
    }

    if p.timeline {
        if shown.elapsed {
            if left_any {
                x += group_gap;
            }
            out.push((WidgetId::Elapsed, Rect::new(x, cy - 16.0, elapsed_w, 32.0)));
            x += elapsed_w;
            left_any = true;
        }
        let seek_x = x + if left_any { seek_gap } else { BAR_KNOB_HOVER_R };
        let rw = right_width(shown);
        let mut rx = bar_w - pad;
        right_buttons(rx - rw, &mut out);
        rx -= rw + if shown.total { group_gap } else { seek_gap };
        if shown.total {
            rx -= total_w;
            out.push((WidgetId::Total, Rect::new(rx, cy - 16.0, total_w, 32.0)));
            rx -= seek_gap;
        }
        let seek_w = (rx - seek_x).max(0.0);
        out.push((
            WidgetId::Seek,
            Rect::new(seek_x, cy - SEEK_TRACK_H / 2.0, seek_w, SEEK_TRACK_H),
        ));
    } else {
        if left_any {
            x += group_gap;
        }
        right_buttons(x, &mut out);
    }
    (bar_w, out)
}
