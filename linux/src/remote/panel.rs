//! The phone remote panel: the rows of the glass panel and the QR code it draws (the same order,
//! texts and states as windows/src/phone_remote/panel.rs).

use lanterna_core::cast::http::remote::qr;

use crate::controls::layout::Rect;
use crate::draw::paint::Painter;
use crate::i18n::{self, Key};
use crate::panels::settings::{Control, Row, RowId};
use crate::theme::Color;

/// QR first, so it stays on screen in a small window, then the link, the code and last the
/// button that turns the remote off, with the phones that are connected.
pub fn remote_rows(address: &str, code: &str, clients: &[String]) -> Vec<Row> {
    let info = |id, key, value: &str| Row {
        id,
        label: i18n::text(key),
        hint: None,
        detail: None,
        disabled: Vec::new(),
        control: Control::Info {
            value: value.to_owned(),
        },
    };
    let action = |id, label, detail, button| Row {
        id,
        label: i18n::text(label),
        hint: None,
        detail: Some(detail),
        disabled: Vec::new(),
        control: Control::Action {
            value: String::new(),
            button: i18n::text(button),
        },
    };
    let phones = if clients.is_empty() {
        i18n::text(Key::RemoteNoPhones).to_owned()
    } else {
        clients.join("\n")
    };
    vec![
        info(RowId::RemoteQr, Key::RemoteScan, ""),
        action(
            RowId::RemoteAddress,
            Key::RemoteAddress,
            address.to_owned(),
            Key::RemoteCopy,
        ),
        info(RowId::RemoteCode, Key::RemoteCode, code),
        action(
            RowId::RemoteStop,
            Key::RemoteConnectedPhones,
            phones,
            Key::RemoteStop,
        ),
    ]
}

/// Modules of white quiet zone around the code, on every side.
const QUIET: usize = 4;

/// The side in dip of one module when the code and its quiet zone must fit `room` dip, a whole
/// number of device pixels so that no module is blurred. 0 when nothing fits.
pub fn module_step(room: f32, hairline: f32) -> f32 {
    let modules = (qr::SIZE + 2 * QUIET) as f32;
    (room / modules / hairline).floor() * hairline
}

/// Draws `matrix` black on white, centred in `rect`, snapped to device pixels.
pub fn draw_qr(p: &Painter, rect: Rect, matrix: &qr::Matrix) {
    let pixels = p.hairline;
    let step = module_step(rect.w.min(rect.h), pixels);
    if step <= 0.0 {
        return;
    }
    let side = (qr::SIZE + 2 * QUIET) as f32 * step;
    let snap = |value: f32| (value / pixels).round() * pixels;
    let left = snap(rect.x + (rect.w - side) / 2.0);
    let top = snap(rect.y + (rect.h - side) / 2.0);
    p.fill_rrect(Rect::new(left, top, side, side), 0.0, Color::white(1.0));
    for (y, row) in matrix.iter().enumerate() {
        let mut x = 0;
        while x < qr::SIZE {
            let start = x;
            while x < qr::SIZE && row[x] {
                x += 1;
            }
            if x == start {
                x += 1;
            } else {
                // A run of dark modules is one rectangle.
                p.fill_rrect(
                    Rect::new(
                        left + (start + QUIET) as f32 * step,
                        top + (y + QUIET) as f32 * step,
                        (x - start) as f32 * step,
                        step,
                    ),
                    0.0,
                    Color::black(1.0),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests;
