//! The bar of a picture.

use super::*;

/// The bar of a picture, left to right: previous, next, play / pause (animations), the elapsed
/// time, the seek bar and the total time (animations with a length), then zoom, rotate, slideshow,
/// settings and full screen. When the bar narrows the optional controls go in a fixed order: total
/// time, elapsed time, rotate, zoom, previous and next together.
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

    let mut show_total = p.timeline;
    let mut show_elapsed = p.timeline;
    let mut show_rotate = true;
    let mut show_zoom = true;
    let mut show_skip = true;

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
    let right_width = |zoom: bool, rotate: bool| -> f32 {
        let count = 3 + usize::from(zoom) + usize::from(rotate);
        count as f32 * btn_s + (count - 1) as f32 * btn_gap
    };
    let required = |skip: bool, elapsed: bool, total: bool, zoom: bool, rotate: bool| -> f32 {
        let lw = left_width(skip);
        let rw = right_width(zoom, rotate);
        if p.timeline {
            let before_seek = lw
                + if elapsed {
                    (if lw > 0.0 { group_gap } else { 0.0 }) + elapsed_w
                } else {
                    0.0
                };
            let after_seek = if total {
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
    let fits = |skip: bool, elapsed: bool, total: bool, zoom: bool, rotate: bool| -> bool {
        required(skip, elapsed, total, zoom, rotate) <= p.width + 0.01
    };

    if show_total && !fits(show_skip, show_elapsed, show_total, show_zoom, show_rotate) {
        show_total = false;
    }
    if show_elapsed && !fits(show_skip, show_elapsed, show_total, show_zoom, show_rotate) {
        show_elapsed = false;
    }
    if show_rotate && !fits(show_skip, show_elapsed, show_total, show_zoom, show_rotate) {
        show_rotate = false;
    }
    if show_zoom && !fits(show_skip, show_elapsed, show_total, show_zoom, show_rotate) {
        show_zoom = false;
    }
    if show_skip && !fits(show_skip, show_elapsed, show_total, show_zoom, show_rotate) {
        show_skip = false;
    }

    let bar_w = if p.timeline {
        p.width
    } else {
        required(show_skip, show_elapsed, show_total, show_zoom, show_rotate).min(p.width)
    };

    let box_at = |x: f32, side: f32| Rect::new(x, cy - side / 2.0, side, side);
    let mut out = Vec::new();
    let mut x = pad;
    let mut left_any = false;
    if show_skip {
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
        if show_elapsed {
            if left_any {
                x += group_gap;
            }
            out.push((WidgetId::Elapsed, Rect::new(x, cy - 16.0, elapsed_w, 32.0)));
            x += elapsed_w;
            left_any = true;
        }
        let seek_x = x + if left_any { seek_gap } else { BAR_KNOB_HOVER_R };
        let rw = right_width(show_zoom, show_rotate);
        let mut rx = bar_w - pad;
        let mut r_start = rx - rw;
        if show_zoom {
            out.push((WidgetId::Zoom, box_at(r_start, btn_s)));
            r_start += btn_s + btn_gap;
        }
        if show_rotate {
            out.push((WidgetId::Rotate, box_at(r_start, btn_s)));
            r_start += btn_s + btn_gap;
        }
        out.push((WidgetId::Slideshow, box_at(r_start, btn_s)));
        r_start += btn_s + btn_gap;
        out.push((WidgetId::Settings, box_at(r_start, btn_s)));
        r_start += btn_s + btn_gap;
        out.push((WidgetId::Fullscreen, box_at(r_start, btn_s)));
        rx -= rw + if show_total { group_gap } else { seek_gap };
        if show_total {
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
        if show_zoom {
            out.push((WidgetId::Zoom, box_at(x, btn_s)));
            x += btn_s + btn_gap;
        }
        if show_rotate {
            out.push((WidgetId::Rotate, box_at(x, btn_s)));
            x += btn_s + btn_gap;
        }
        out.push((WidgetId::Slideshow, box_at(x, btn_s)));
        x += btn_s + btn_gap;
        out.push((WidgetId::Settings, box_at(x, btn_s)));
        x += btn_s + btn_gap;
        out.push((WidgetId::Fullscreen, box_at(x, btn_s)));
    }
    (bar_w, out)
}
