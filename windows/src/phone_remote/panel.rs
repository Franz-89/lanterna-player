use crate::app::App;
use crate::controls::osd::Osd;
use crate::draw::SettingsUi;
use crate::draw::gfx::Canvas;
use crate::input::text_of;
use crate::panels::overlay::OverlayKind;
use crate::panels::settings::settings_panel::{PanelKind, Row, rows_panel};
use crate::platform::{clipboard, util::Rect};
use crate::strings::Key;
use crate::theme::Color;
use lanterna_core::cast::http::remote::qr;
use lanterna_core::panels::remote::{qr_shape, remote_rows};

impl App {
    pub(super) fn show_phone_remote_panel(&mut self) {
        if self.leave_editor_for(App::show_phone_remote_panel) {
            return;
        }
        let rows = self.phone_remote_rows();
        let qr = self.remote.image.clone();
        self.show_overlay(OverlayKind::PhoneRemote, |app| {
            app.with_ui(|ui| {
                let height = ui.settings_rect_px().h / ui.scale;
                let mut panel = rows_panel(PanelKind::Remote, rows, height);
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
        let clients: Vec<String> = self
            .remote
            .clients
            .iter()
            .map(ToString::to_string)
            .collect();
        remote_rows(&control.address(), control.code(), &clients, &text_of)
    }
}

pub(crate) fn draw_qr(canvas: &Canvas, rect: Rect, matrix: &qr::Matrix) {
    if let Some(shape) = qr_shape(rect, matrix, canvas.hairline()) {
        canvas.fill_rrect(shape.plate, 0.0, Color::white(1.0));
        for dark in shape.dark {
            canvas.fill_rrect(dark, 0.0, Color::black(1.0));
        }
    }
}
