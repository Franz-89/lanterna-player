//! The playlist panel of the compositor.

use crate::draw::SettingsUi;
use crate::draw::Ui;
use crate::draw::gfx::Result;
use crate::panels::playlist::playlist_panel::{self, PlaylistPanel};
use crate::panels::settings::settings_panel::{PanelKind, rows_panel};

impl Ui {
    pub fn open_playlist(&mut self, paths: Vec<std::path::PathBuf>, current: usize) -> Result<()> {
        let height = self.settings_rect_px().h / self.scale;
        let width = PlaylistPanel::width_for(self.client_dip().0);
        let panel = PlaylistPanel::new(width, height, paths, current);
        self.replace_overlay(|_, t| SettingsUi {
            playlist: Some(panel),
            ..SettingsUi::bare(rows_panel(PanelKind::Settings, Vec::new(), height), t)
        })
    }

    pub fn playlist_ref(&self) -> Option<&PlaylistPanel> {
        self.settings.as_ref()?.playlist.as_ref()
    }

    pub fn playlist_mut(&mut self) -> Option<&mut PlaylistPanel> {
        self.settings.as_mut()?.playlist.as_mut()
    }

    pub fn playlist_hit(&self, x_px: i32, y_px: i32) -> Option<Option<playlist_panel::Part>> {
        let panel = self.playlist_ref()?;
        self.overlay_hit(x_px, y_px, |x, y| panel.hit(x, y))
    }
}
