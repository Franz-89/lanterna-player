//! The About panel of the compositor.

use crate::draw::SettingsUi;
use crate::draw::Ui;
use crate::draw::gfx::Result;
use crate::panels::about::about_panel::{self, AboutPanel};
use crate::panels::settings::settings_panel::{PanelKind, rows_panel};

impl Ui {
    /// Shows the About panel in the overlay (replacing the settings if they are shown).
    pub fn open_about(
        &mut self,
        components: Vec<about_panel::Component>,
        has_licences: bool,
        has_notices: bool,
    ) -> Result<()> {
        let height = self.settings_rect_px().h / self.scale;
        let panel = AboutPanel::new(
            env!("CARGO_PKG_VERSION"),
            components,
            has_licences,
            has_notices,
            height,
        );
        self.replace_overlay(|prev, t| match prev {
            Some(s) => SettingsUi {
                about: Some(panel),
                shortcuts: None,
                playlist: None,
                ..s
            },
            None => SettingsUi {
                about: Some(panel),
                ..SettingsUi::bare(rows_panel(PanelKind::Settings, Vec::new(), height), t)
            },
        })
    }

    pub fn about_mut(&mut self) -> Option<&mut AboutPanel> {
        self.settings.as_mut().and_then(|s| s.about.as_mut())
    }

    /// What lies under a client-pixel point while the About panel is shown: `None` outside the panel.
    pub fn about_hit(&self, x_px: i32, y_px: i32) -> Option<Option<about_panel::Part>> {
        let a = self.settings.as_ref()?.about.as_ref()?;
        self.overlay_hit(x_px, y_px, |x, y| a.hit(x, y))
    }
}
