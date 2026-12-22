//! The bar of a 3D model.

use super::*;

/// Which optional parts of the model bar are shown.
#[derive(Clone, Copy)]
struct Shown {
    /// Previous and next, together.
    skip: bool,
    reset: bool,
    turntable: bool,
    wireframe: bool,
    info: bool,
}

/// The bar of a 3D model, as wide as what it holds and left to right: previous, next, reset view,
/// turntable, wireframe, information and full screen. When the bar narrows the optional controls go
/// in a fixed order: information, wireframe, turntable, reset view, previous and next together.
pub(super) fn compute_model_layout(p: &LayoutParams) -> (f32, Vec<(WidgetId, Rect)>) {
    use theme::*;
    let cy = p.mode.height() / 2.0;
    let (pad, btn_s, btn_gap, group_gap) = (BAR_PAD, BUTTON_SIZE, BAR_BUTTON_GAP, 8.0);
    let mut shown = Shown {
        skip: true,
        reset: true,
        turntable: true,
        wireframe: true,
        info: true,
    };
    let required = |s: Shown| -> f32 {
        let left = if s.skip { 2.0 * btn_s + btn_gap } else { 0.0 };
        // Full screen is always there.
        let count = 1
            + usize::from(s.reset)
            + usize::from(s.turntable)
            + usize::from(s.wireframe)
            + usize::from(s.info);
        let right = count as f32 * btn_s + (count - 1) as f32 * btn_gap;
        let between = if s.skip { group_gap } else { 0.0 };
        pad + left + between + right + pad
    };
    let fits = |s: Shown| required(s) <= p.width + 0.01;
    if shown.info && !fits(shown) {
        shown.info = false;
    }
    if shown.wireframe && !fits(shown) {
        shown.wireframe = false;
    }
    if shown.turntable && !fits(shown) {
        shown.turntable = false;
    }
    if shown.reset && !fits(shown) {
        shown.reset = false;
    }
    if shown.skip && !fits(shown) {
        shown.skip = false;
    }
    let bar_w = required(shown).min(p.width);
    let box_at = |x: f32| Rect::new(x, cy - btn_s / 2.0, btn_s, btn_s);
    let mut out = Vec::new();
    let mut x = pad;
    if shown.skip {
        out.push((WidgetId::Previous, box_at(x)));
        x += btn_s + btn_gap;
        out.push((WidgetId::Next, box_at(x)));
        x += btn_s + group_gap;
    }
    let right = [
        (shown.reset, WidgetId::ResetView),
        (shown.turntable, WidgetId::Turntable),
        (shown.wireframe, WidgetId::Wireframe),
        (shown.info, WidgetId::Info),
        (true, WidgetId::Fullscreen),
    ];
    for (_, id) in right.into_iter().filter(|(on, _)| *on) {
        out.push((id, box_at(x)));
        x += btn_s + btn_gap;
    }
    (bar_w, out)
}
