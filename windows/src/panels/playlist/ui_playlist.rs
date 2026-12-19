//! The playlist panel of the compositor.

use crate::draw::Ui;
use crate::panels::playlist::playlist_panel::{self, PlaylistPanel};
use crate::panels::settings::settings_panel::SettingsPanel;
use crate::draw::gfx::Result;
use crate::draw::SettingsUi;

impl Ui {
    pub fn open_playlist(&mut self, paths: Vec<std::path::PathBuf>, current: usize) -> Result<()> {
        let height = self.settings_rect_px().h / self.scale;
        let width = PlaylistPanel::width_for(self.client_dip().0);
        let panel = PlaylistPanel::new(width, height, paths, current);
        let t = self.settings_t();
        let before = self.content_width_px();
        self.settings = Some(SettingsUi {
            model: SettingsPanel::new(Vec::new(), height), about: None, shortcuts: None, playlist: Some(panel), t,
        });
        if self.content_width_px() != before {
            self.layout();
        }
        self.draw_settings()
    }

    pub fn playlist_ref(&self) -> Option<&PlaylistPanel> {
        self.settings.as_ref()?.playlist.as_ref()
    }

    pub fn playlist_mut(&mut self) -> Option<&mut PlaylistPanel> {
        self.settings.as_mut()?.playlist.as_mut()
    }

    pub fn playlist_hit(&self, x_px: i32, y_px: i32) -> Option<Option<playlist_panel::Part>> {
        let panel = self.playlist_ref()?;
        let r = self.settings_rect_px();
        let (x, y) = (x_px as f32, y_px as f32);
        r.contains(x, y).then(|| panel.hit((x - r.x) / self.scale, (y - r.y) / self.scale))
    }
}
