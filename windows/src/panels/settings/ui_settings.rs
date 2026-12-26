//! The settings panel of the compositor.

use lanterna_core::panels::gear::gear_width;

use crate::draw::SettingsUi;
use crate::draw::Ui;
use crate::draw::gfx::Result;
use crate::panels::playlist::playlist_panel::PlaylistPanel;
use crate::panels::settings::settings_panel::{PanelKind, Part, Row, rows_panel};
use crate::platform::util::Rect;
use crate::theme;

impl Ui {
    pub fn settings_open(&self) -> bool {
        self.settings.is_some()
    }

    pub fn open_settings(&mut self, rows: Vec<Row>) -> Result<()> {
        let height = self.settings_rect_px().h / self.scale;
        self.replace_overlay(|_, t| {
            SettingsUi::bare(rows_panel(PanelKind::Settings, rows, height), t)
        })
    }

    pub fn close_settings(&mut self) -> Result<()> {
        let before = self.content_width_px();
        self.settings = None;
        if self.content_width_px() != before {
            self.layout();
        } else {
            self.layout_prompts();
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
        let gear_w = gear_width(self.client_dip().0);
        let gear_max_h = self.gear_max_height_dip();
        if let Some(s) = self.settings.as_mut() {
            s.model.set_height(h);
            if let Some(a) = s.about.as_mut() {
                a.set_height(h);
            }
            if let Some(p) = s.playlist.as_mut() {
                p.set_size(playlist_w, h);
            }
            if let Some(e) = s.edit.as_mut() {
                e.panel.set_height(h);
            }
            if let Some(c) = s.convert.as_mut() {
                c.set_size(theme::SETTINGS_W, h);
            }
            if let Some(g) = s.gear.as_mut() {
                g.width = gear_w;
                g.set_max_height(gear_max_h);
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
        if self.gear_ref().is_some() {
            return self.gear_rect_px();
        }
        let w = self.overlay_width() * self.scale;
        let inset = (theme::SETTINGS_INSET * self.scale).round();
        Rect::new(
            (self.client_px.0 as f32 - w - inset).round(),
            inset,
            w,
            (self.client_px.1 as f32 - 2.0 * inset).max(0.0),
        )
    }

    /// A client-pixel point in the overlay's own coordinates (dip, origin at the panel's corner).
    pub fn overlay_local_point(&self, x_px: i32, y_px: i32) -> (f32, f32) {
        let r = self.settings_rect_px();
        (
            (x_px as f32 - r.x) / self.scale,
            (y_px as f32 - r.y) / self.scale,
        )
    }

    /// Runs the panel's own hit test for a client-pixel point: `None` outside the overlay, otherwise what
    /// `hit` finds at the panel-local position.
    pub fn overlay_hit<T>(
        &self,
        x_px: i32,
        y_px: i32,
        hit: impl FnOnce(f32, f32) -> Option<T>,
    ) -> Option<Option<T>> {
        if !self.settings_rect_px().contains(x_px as f32, y_px as f32) {
            return None;
        }
        let (x, y) = self.overlay_local_point(x_px, y_px);
        Some(hit(x, y))
    }

    /// Panel-local rectangle (dip) converted to client pixels.
    pub fn overlay_rect_to_px(&self, r: Rect) -> Rect {
        let origin = self.settings_rect_px();
        let k = self.scale;
        Rect::new(origin.x + r.x * k, origin.y + r.y * k, r.w * k, r.h * k)
    }

    /// What lies under a client-pixel point while the overlay is open: `None` outside the panel.
    pub fn settings_hit(&self, x_px: i32, y_px: i32) -> Option<Option<Part>> {
        let s = self.settings.as_ref()?;
        self.overlay_hit(x_px, y_px, |x, y| s.model.hit(x, y))
    }

    /// Panel-local rectangle of a part, converted to client pixels.
    #[cfg(test)]
    pub fn settings_part_rect_px(&self, part: Part) -> Option<Rect> {
        let s = self.settings.as_ref()?;
        let r = s.model.parts().into_iter().find(|(p, _)| *p == part)?.1;
        Some(self.overlay_rect_to_px(r))
    }
}
