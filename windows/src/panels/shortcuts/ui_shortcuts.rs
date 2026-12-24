//! The shortcuts panel of the compositor.

use crate::draw::SettingsUi;
use crate::draw::Ui;
use crate::draw::gfx::Result;
use crate::panels::settings::settings_panel::{PanelKind, rows_panel};
use crate::panels::shortcuts::shortcuts_panel::{self, ShortcutsPanel};
pub use lanterna_kit::gfx;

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
    pub fn open_shortcuts(&mut self, model_open: bool) -> Result<()> {
        let height = self.settings_rect_px().h / self.scale;
        // The widths come from DirectWrite, once, so the long texts of other languages fit.
        let fonts = gfx::Fonts::new()?;
        let measure = |t: &str, face| match face {
            shortcuts_panel::Face::Cap => fonts.measure(t, &fonts.button),
            shortcuts_panel::Face::Desc => fonts.measure(t, &fonts.note),
        };
        let panel =
            shortcuts_panel::shortcuts_panel(self.shortcuts_width(), height, &measure, model_open);
        self.replace_overlay(|prev, t| match prev {
            Some(s) => SettingsUi {
                about: None,
                shortcuts: Some(panel),
                playlist: None,
                ..s
            },
            None => SettingsUi {
                shortcuts: Some(panel),
                ..SettingsUi::bare(rows_panel(PanelKind::Settings, Vec::new(), height), t)
            },
        })
    }

    pub fn shortcuts_mut(&mut self) -> Option<&mut ShortcutsPanel> {
        self.settings.as_mut().and_then(|s| s.shortcuts.as_mut())
    }

    /// What lies under a client-pixel point while the shortcuts panel is shown: `None` outside the panel.
    pub fn shortcuts_hit(&self, x_px: i32, y_px: i32) -> Option<Option<shortcuts_panel::Part>> {
        let p = self.shortcuts_ref()?;
        self.overlay_hit(x_px, y_px, |x, y| p.hit(x, y))
    }
}
