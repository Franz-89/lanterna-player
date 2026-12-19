//! The settings panel of the compositor.

use crate::draw::Ui;
use crate::panels::playlist::playlist_panel::PlaylistPanel;
use crate::panels::settings::settings_panel::{Part, Row, SettingsPanel};
use crate::platform::util::Rect;
use crate::theme;
use crate::draw::gfx::Result;
use crate::draw::{SettingsUi};

impl Ui {
    pub fn settings_open(&self) -> bool {
        self.settings.is_some()
    }

    pub fn open_settings(&mut self, rows: Vec<Row>) -> Result<()> {
        let height = self.settings_rect_px().h / self.scale;
        let t = self.settings_t();
        let before = self.content_width_px();
        self.settings = Some(SettingsUi {
            model: SettingsPanel::new(rows, height),
            about: None,
            shortcuts: None,
            playlist: None,
            t,
        });
        if self.content_width_px() != before {
            self.layout();
        }
        self.draw_settings()
    }

    pub fn close_settings(&mut self) -> Result<()> {
        let before = self.content_width_px();
        self.settings = None;
        if self.content_width_px() != before {
            self.layout();
        }
        Ok(())
    }

    pub fn settings_t(&self) -> f32 {
        self.settings.as_ref().map_or(0.0, |s| s.t)
    }

    pub fn set_settings_t(&mut self, t: f32) -> Result<()> {
        let before = self.content_width_px();
        if let Some(s) = self.settings.as_mut() {
            s.t = t.clamp(0.0, 1.0);
        }
        if self.content_width_px() != before {
            self.layout();
        }
        Ok(())
    }

    pub fn draw_settings(&self) -> Result<()> {
        self.settings_dirty.set(true);
        Ok(())
    }

    pub fn sync_settings_height(&mut self) {
        let before = self.content_width_px();
        let h = self.settings_rect_px().h / self.scale;
        let playlist_w = PlaylistPanel::width_for(self.client_dip().0);
        if let Some(s) = self.settings.as_mut() {
            s.model.set_height(h);
            if let Some(a) = s.about.as_mut() {
                a.set_height(h);
            }
            if let Some(p) = s.playlist.as_mut() {
                p.set_size(playlist_w, h);
            }
        }
        let w = self.shortcuts_width();
        if let Some(p) = self.settings.as_mut().and_then(|s| s.shortcuts.as_mut()) {
            p.set_size(w, h);
        }
        if self.content_width_px() != before {
            self.layout();
        }
    }

    /// Where the overlay sits when fully shown, in client pixels.
    pub fn settings_rect_px(&self) -> Rect {
        let w = self.overlay_width() * self.scale;
        let inset = (theme::SETTINGS_INSET * self.scale).round();
        Rect::new((self.client_px.0 as f32 - w - inset).round(), inset, w, (self.client_px.1 as f32 - 2.0 * inset).max(0.0))
    }

    /// What lies under a client-pixel point while the overlay is open: `None` outside the panel.
    pub fn settings_hit(&self, x_px: i32, y_px: i32) -> Option<Option<Part>> {
        let s = self.settings.as_ref()?;
        let r = self.settings_rect_px();
        if !r.contains(x_px as f32, y_px as f32) {
            return None;
        }
        Some(s.model.hit((x_px as f32 - r.x) / self.scale, (y_px as f32 - r.y) / self.scale))
    }

    /// Panel-local rectangle of a part, converted to client pixels.
    #[cfg(test)]
    pub fn settings_part_rect_px(&self, part: Part) -> Option<Rect> {
        let s = self.settings.as_ref()?;
        let origin = self.settings_rect_px();
        let r = s.model.parts().into_iter().find(|(p, _)| *p == part)?.1;
        let k = self.scale;
        Some(Rect::new(origin.x + r.x * k, origin.y + r.y * k, r.w * k, r.h * k))
    }
}
