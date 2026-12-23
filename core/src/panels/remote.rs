//! The rows of the phone remote panel and the geometry of its QR code.

use super::settings::{Control, Row, RowId};
use crate::cast::http::remote::qr;
use crate::controls::Rect;
use crate::input::Texts;

/// QR first, so it stays on screen in a small window, then the link, the code and last the button that turns the
/// remote off, with the phones that are connected.
pub fn remote_rows(address: &str, code: &str, clients: &[String], text: Texts) -> Vec<Row> {
    let action = |id, label, detail: String, button| Row {
        detail: Some(detail),
        ..Row::new(
            id,
            text(label),
            Control::Action {
                value: String::new(),
                button: text(button),
                enabled: true,
            },
        )
    };
    let phones = if clients.is_empty() {
        text("remote_no_phones").to_owned()
    } else {
        clients.join("\n")
    };
    vec![
        Row::info(RowId::RemoteQr, text("remote_scan"), String::new()),
        action(
            RowId::RemoteAddress,
            "remote_address",
            address.to_owned(),
            "remote_copy",
        ),
        Row::info(RowId::RemoteCode, text("remote_code"), code.to_owned()),
        action(
            RowId::RemoteStop,
            "remote_connected_phones",
            phones,
            "remote_stop",
        ),
    ]
}

/// Modules of white quiet zone around the code, on every side.
const QUIET: usize = 4;

/// A QR code as rectangles to fill.
#[derive(Debug, Clone, PartialEq)]
pub struct QrShape {
    /// The white square with the quiet zone.
    pub plate: Rect,
    /// The black ones: a run of dark modules is one rectangle.
    pub dark: Vec<Rect>,
}

/// `matrix` centred in `rect`. A module is a whole number of device pixels, each `pixel` wide, so that none is
/// blurred; `None` when not even one pixel for each fits.
pub fn qr_shape(rect: Rect, matrix: &qr::Matrix, pixel: f32) -> Option<QrShape> {
    let modules = (qr::SIZE + 2 * QUIET) as f32;
    let step = (rect.w.min(rect.h) / modules / pixel).floor() * pixel;
    if step <= 0.0 {
        return None;
    }
    let side = modules * step;
    let snap = |value: f32| (value / pixel).round() * pixel;
    let left = snap(rect.x + (rect.w - side) / 2.0);
    let top = snap(rect.y + (rect.h - side) / 2.0);
    let mut dark = Vec::new();
    for (y, row) in matrix.iter().enumerate() {
        let mut x = 0;
        while x < qr::SIZE {
            let start = x;
            while x < qr::SIZE && row[x] {
                x += 1;
            }
            if x == start {
                x += 1;
                continue;
            }
            dark.push(Rect::new(
                left + (start + QUIET) as f32 * step,
                top + (y + QUIET) as f32 * step,
                (x - start) as f32 * step,
                step,
            ));
        }
    }
    Some(QrShape {
        plate: Rect::new(left, top, side, side),
        dark,
    })
}

#[cfg(test)]
mod tests;
