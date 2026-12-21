use crate::app::App;
use crate::controls::osd::Osd;
use crate::draw::SettingsUi;
use crate::draw::gfx::Canvas;
use crate::panels::overlay::OverlayKind;
use crate::panels::settings::settings_panel::{Control, Row, RowId, SettingsPanel, Stop};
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
                let panel = new_panel(rows, ui.settings_rect_px().h / ui.scale, qr);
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
        build_rows(&control.address(), control.code(), &clients)
    }
}

/// The panel opens on the copy-link row: the scaffold focuses the first control, which must
/// never be the one that turns the remote off.
fn new_panel(rows: Vec<Row>, height: f32, qr: Option<Box<qr::Matrix>>) -> SettingsPanel {
    let mut panel = SettingsPanel::new(rows, height);
    panel.title = Key::RemoteTitle;
    panel.remote_qr = qr;
    if let Some(i) = panel.rows.iter().position(|r| r.id == RowId::RemoteAddress) {
        panel.focus = Stop::Row(i);
    }
    panel
}

/// QR first so it stays on screen in small windows, then the link, the code and the stop button.
fn build_rows(address: &str, code: &str, clients: &[String]) -> Vec<Row> {
    {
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
        let clients = if clients.is_empty() {
            strings::text(Key::RemoteNoPhones).to_owned()
        } else {
            clients.join("\n")
        };
        vec![
            info(RowId::RemoteQr, Key::RemoteScan, String::new()),
            action(
                RowId::RemoteAddress,
                Key::RemoteAddress,
                Some(address.to_owned()),
                Key::RemoteCopy,
            ),
            info(RowId::RemoteCode, Key::RemoteCode, code.to_owned()),
            action(
                RowId::RemoteStop,
                Key::RemoteConnectedPhones,
                Some(clients),
                Key::RemoteStop,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<Row> {
        build_rows("http://192.168.1.5:4000/r/abc/", "abc", &[])
    }

    #[test]
    fn qr_is_the_first_row_and_stop_the_last() {
        let rows = rows();
        assert_eq!(rows.first().map(|r| r.id), Some(RowId::RemoteQr));
        assert_eq!(rows.last().map(|r| r.id), Some(RowId::RemoteStop));
    }

    #[test]
    fn qr_ends_within_a_small_window() {
        let panel = new_panel(rows(), 700.0, None);
        let bottom = panel.row_top(0) + panel.rows[0].height();
        assert!(bottom < 400.0, "QR row ends at {bottom}");
    }

    #[test]
    fn opens_on_copy_link_not_on_stop() {
        let panel = new_panel(rows(), 700.0, None);
        let Stop::Row(i) = panel.focus else {
            panic!("focus on the close button");
        };
        assert_eq!(panel.rows[i].id, RowId::RemoteAddress);
        assert!(!panel.focus_visible);
    }
}
