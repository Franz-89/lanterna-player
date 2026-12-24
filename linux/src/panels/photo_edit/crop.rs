//! The crop frame over the picture: what is cut away in the dark, the frame with its handles, and the lines at the
//! thirds while it is dragged.

use lanterna_core::panels::photo_edit::PartId;

use super::EditUi;
use super::geometry::{handle_arms, outside, whole_at_the_border};
use crate::controls::layout::Rect;
use crate::draw::paint::{Painter, line};
use crate::theme::{self, Color};

/// The colours and the thickness of the frame.
const OUTSIDE: Color = Color::black(0.58);
const LINE: Color = Color::white(0.96);
const EDGE: Color = Color::black(0.55);
/// Thickness of the frame in dip.
const THICK: f32 = 1.5;

/// Paints the frame of `edit` on a picture surface `size` big (dip), with its origin at the origin of `p`.
pub fn draw_crop(p: &Painter, edit: &EditUi, size: (f32, f32)) {
    let Some(frame) = edit.panel.crop_frame() else {
        return;
    };
    let scale = edit.scale.max(f64::MIN_POSITIVE) as f32;
    // Whole pixels, so that nothing of the frame is blurred.
    let dip = |v: f64| v.round() as f32 / scale;
    let [x, y, w, h] = frame.rect();
    let (left, top, right, bottom) = (dip(x), dip(y), dip(x + w), dip(y + h));
    let r = Rect::new(left, top, right - left, bottom - top);
    for part in outside(size, r) {
        p.fill_rrect(part, 0.0, OUTSIDE);
    }
    let focused = edit.panel.focus_visible && edit.panel.focus() == PartId::CropFrame;
    let color = if focused { theme::FOCUS_RING } else { LINE };
    if edit.framing || focused {
        for [x1, y1, x2, y2] in frame.thirds() {
            let (a, b) = ((dip(x1), dip(y1)), (dip(x2), dip(y2)));
            line(p, a, b, 2.0 * p.hairline, EDGE.faded(0.6));
            line(p, a, b, p.hairline, LINE.faded(0.75));
        }
    }
    let r = whole_at_the_border(r, size, THICK);
    p.stroke_rrect(r.inflate(THICK, THICK), 0.0, THICK, EDGE);
    p.stroke_rrect(r, 0.0, THICK, color);
    for (width, stroke) in [(THICK * 2.0 + 2.5, EDGE), (THICK * 2.0, color)] {
        for (a, b) in handle_arms(r, width) {
            line(p, a, b, width, stroke);
        }
    }
}
