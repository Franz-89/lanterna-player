//! The shortcuts panel of the compositor.

use crate::draw::Ui;
pub use lanterna_kit::gfx;
use crate::panels::settings::settings_panel::SettingsPanel;
use crate::panels::shortcuts::shortcuts_panel::{self, ShortcutsPanel};
use crate::draw::gfx::Result;
use crate::draw::SettingsUi;

impl Ui {
    /// Width of the shortcuts panel for the current window, in dip.
    pub(crate) fn shortcuts_width(&self) -> f32 {
        ShortcutsPanel::width_for(self.client_dip().0)
    }

    pub fn shortcuts_ref(&self) -> Option<&ShortcutsPanel> {
        self.settings.as_ref()?.shortcuts.as_ref()
    }

    /// Shows the shortcuts panel in the overlay (replacing the settings or the About panel if shown). It is
    /// built here, on first use, so that the startup path never pays for it.
    pub fn open_shortcuts(&mut self) -> Result<()> {
        let height = self.settings_rect_px().h / self.scale;
        // The widths come from DirectWrite, once, so the long texts of other languages fit.
        let fonts = gfx::Fonts::new()?;
        let measure = |t: &str, face| match face {
            shortcuts_panel::Face::Cap => fonts.measure(t, &fonts.button),
            shortcuts_panel::Face::Desc => fonts.measure(t, &fonts.note),
        };
        let panel = ShortcutsPanel::new(self.shortcuts_width(), height, &measure);
        let t = self.settings_t();
        let before = self.content_width_px();
        match self.settings.as_mut() {
            Some(s) => {
                s.about = None;
                s.shortcuts = Some(panel);
                s.playlist = None;
            }
            None => {
                self.settings = Some(SettingsUi {
                    model: SettingsPanel::new(Vec::new(), height),
                    about: None,
                    shortcuts: Some(panel),
                    playlist: None,
                    t,
                })
            }
        }
        if self.content_width_px() != before {
            self.layout();
        }
        self.draw_settings()
    }

    pub fn shortcuts_mut(&mut self) -> Option<&mut ShortcutsPanel> {
        self.settings.as_mut().and_then(|s| s.shortcuts.as_mut())
    }

    /// What lies under a client-pixel point while the shortcuts panel is shown: `None` outside the panel.
    pub fn shortcuts_hit(&self, x_px: i32, y_px: i32) -> Option<Option<shortcuts_panel::Part>> {
        let p = self.shortcuts_ref()?;
        let r = self.settings_rect_px();
        if !r.contains(x_px as f32, y_px as f32) {
            return None;
        }
        Some(p.hit(
            (x_px as f32 - r.x) / self.scale,
            (y_px as f32 - r.y) / self.scale,
        ))
    }
}
