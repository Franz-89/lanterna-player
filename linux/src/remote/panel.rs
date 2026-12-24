//! The QR code of the phone remote panel.

use lanterna_core::cast::http::remote::qr;
use lanterna_core::panels::remote::qr_shape;

use crate::controls::layout::Rect;
use crate::draw::paint::Painter;
use crate::theme::Color;

/// Draws `matrix` black on white, centred in `rect`, snapped to device pixels.
pub fn draw_qr(p: &Painter, rect: Rect, matrix: &qr::Matrix) {
    if let Some(shape) = qr_shape(rect, matrix, p.hairline) {
        p.fill_rrect(shape.plate, 0.0, Color::white(1.0));
        for dark in shape.dark {
            p.fill_rrect(dark, 0.0, Color::black(1.0));
        }
    }
}
