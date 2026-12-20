use crate::app::App;
use crate::controls::osd::Osd;
use crate::draw::SettingsUi;
use crate::draw::gfx::Canvas;
use crate::panels::overlay::OverlayKind;
use crate::panels::settings::settings_panel::{Control, Row, RowId, SettingsPanel};
use crate::platform::{clipboard, util::Rect};
use crate::strings::{self, Key};
use crate::theme::Color;
use lanterna_core::cast::http::remote::qr;

pub(crate) const QR_HEIGHT: f32 = 164.0;

impl App {
    pub(super) fn show_phone_remote_panel(&mut self) {
        let rows = self.phone_remote_rows();
        let qr = self.remote.image.clone();
        self.show_overlay(OverlayKind::PhoneRemote, |app| {
            app.with_ui(|ui| {
                let mut panel = SettingsPanel::new(rows, ui.settings_rect_px().h / ui.scale);
                panel.title = Key::RemoteTitle;
                panel.remote_qr = qr;
                ui.replace_overlay(|_, t| SettingsUi::bare(panel, t))
            });
        });
    }

    pub(super) fn refresh_phone_remote_panel(&mut self) {
        if self.remote.panel_open {
            let rows = self.phone_remote_rows();
            if let Some(model) = self.settings_model() {
                model.set_rows(rows);
                self.dirty_settings = true;
            }
        }
    }

    pub(crate) fn copy_phone_remote(&mut self) {
        let Some(remote) = &self.remote.control else {
            return;
        };
        match clipboard::write(self.hwnd, &remote.address()) {
            Ok(()) => self.osd(Key::RemoteCopied),
            Err(_) => self.osd(Osd::error(Key::RemoteCopyFailed)),
        }
    }

    fn phone_remote_rows(&self) -> Vec<Row> {
        let Some(control) = &self.remote.control else {
            return Vec::new();
        };
        let info = |id, key, value| Row {
            id,
            label: strings::text(key),
            hint: None,
            detail: None,
            control: Control::Info { value },
        };
        let action = |id, label, detail, button| Row {
            id,
            label: strings::text(label),
            hint: None,
            detail,
            control: Control::Action {
                value: String::new(),
                button: strings::text(button),
                enabled: true,
            },
        };
        let clients = if self.remote.clients.is_empty() {
            strings::text(Key::RemoteNoPhones).to_owned()
        } else {
            self.remote
                .clients
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        };
        vec![
            action(
                RowId::RemoteStop,
                Key::RemoteConnectedPhones,
                Some(clients),
                Key::RemoteStop,
            ),
            info(RowId::RemoteQr, Key::RemoteScan, String::new()),
            action(
                RowId::RemoteAddress,
                Key::RemoteAddress,
                Some(control.address()),
                Key::RemoteCopy,
            ),
            info(
                RowId::RemoteCode,
                Key::RemoteCode,
                control.code().to_owned(),
            ),
        ]
    }
}

pub(crate) fn draw_qr(canvas: &Canvas, rect: Rect, matrix: &qr::Matrix) {
    const QUIET: usize = 4;
    let pixels = canvas.hairline();
    let modules = (qr::SIZE + 2 * QUIET) as f32;
    let step = (rect.w.min(rect.h) / modules / pixels).floor() * pixels;
    if step <= 0.0 {
        return;
    }
    let side = modules * step;
    let snap = |value: f32| (value / pixels).round() * pixels;
    let left = snap(rect.x + (rect.w - side) / 2.0);
    let top = snap(rect.y + (rect.h - side) / 2.0);
    canvas.fill_rrect(Rect::new(left, top, side, side), 0.0, Color::white(1.0));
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
                canvas.fill_rrect(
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
