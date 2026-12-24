//! The crop frame over the picture: what is cut away in the dark, the frame with its handles, and the lines at the
//! thirds while it is dragged.

use lanterna_core::panels::photo_edit::PartId;

use super::EditUi;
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
    let shape = frame.shape(size, edit.scale as f32, THICK);
    for part in shape.outside {
        p.fill_rrect(part, 0.0, OUTSIDE);
    }
    let focused = edit.panel.focus_visible && edit.panel.focus() == PartId::CropFrame;
    let color = if focused { theme::FOCUS_RING } else { LINE };
    if edit.framing || focused {
        for (a, b) in shape.thirds {
            line(p, a, b, 2.0 * p.hairline, EDGE.faded(0.6));
            line(p, a, b, p.hairline, LINE.faded(0.75));
        }
    }
    let r = shape.frame;
    p.stroke_rrect(r.inflate(THICK, THICK), 0.0, THICK, EDGE);
    p.stroke_rrect(r, 0.0, THICK, color);
    for ((width, arms), stroke) in shape.arms.into_iter().zip([EDGE, color]) {
        for (a, b) in arms {
            line(p, a, b, width, stroke);
        }
    }
}
