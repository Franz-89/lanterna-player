//! The About panel of the compositor.

use crate::draw::Ui;
use crate::panels::about::about_panel::{self, AboutPanel};
use crate::panels::settings::settings_panel::SettingsPanel;
use crate::platform::util::Rect;
use crate::draw::gfx::Result;
use crate::draw::SettingsUi;

impl Ui {
    /// Shows the About panel in the overlay (replacing the settings if they are shown).
    pub fn open_about(&mut self, components: Vec<about_panel::Component>, has_licences: bool, has_notices: bool) -> Result<()> {
        let height = self.settings_rect_px().h / self.scale;
        let panel = AboutPanel::new(components, has_licences, has_notices, height);
        let t = self.settings_t();
        let before = self.content_width_px();
        match self.settings.as_mut() {
            Some(s) => {
                s.about = Some(panel);
                s.shortcuts = None;
                s.playlist = None;
            }
            None => {
                self.settings = Some(SettingsUi {
                    model: SettingsPanel::new(Vec::new(), height),
                    about: Some(panel),
                    shortcuts: None,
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

    pub fn about_mut(&mut self) -> Option<&mut AboutPanel> {
        self.settings.as_mut().and_then(|s| s.about.as_mut())
    }

    /// What lies under a client-pixel point while the About panel is shown: `None` outside the panel.
    pub fn about_hit(&self, x_px: i32, y_px: i32) -> Option<Option<about_panel::Part>> {
        let a = self.settings.as_ref()?.about.as_ref()?;
        let r = self.settings_rect_px();
        if !r.contains(x_px as f32, y_px as f32) {
            return None;
        }
        Some(a.hit((x_px as f32 - r.x) / self.scale, (y_px as f32 - r.y) / self.scale))
    }

    /// Panel-local rectangle (dip) converted to client pixels.
    pub fn about_local_to_px(&self, r: Rect) -> Rect {
        let origin = self.settings_rect_px();
        let k = self.scale;
        Rect::new(origin.x + r.x * k, origin.y + r.y * k, r.w * k, r.h * k)
    }
}
