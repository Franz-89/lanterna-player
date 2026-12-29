//! The gear panel of the compositor.

use std::time::Instant;

use lanterna_core::panels::gear::{gear_max_height, gear_rect, gear_width};

use crate::draw::SettingsUi;
use crate::draw::Ui;
use crate::draw::gfx::Result;
use crate::menus::menu::MenuState;
use crate::panels::gear::gear_panel::{GearPage, GearPanel, Part};
use crate::panels::settings::settings_panel::{PanelKind, rows_panel};
use crate::platform::util::Rect;

impl Ui {
    pub fn open_gear(
        &mut self,
        page: GearPage,
        state: &MenuState,
        loaded_at: Option<Instant>,
        focus_visible: bool,
    ) -> Result<()> {
        let max_h = self.gear_max_height_dip();
        let mut panel = GearPanel::new(state, max_h, loaded_at, focus_visible);
        panel.width = gear_width(self.client_dip().0);
        if page != GearPage::Root {
            panel.open_subpanel(page, state);
        }
        self.replace_overlay(|_, t| SettingsUi {
            gear: Some(panel),
            ..SettingsUi::bare(rows_panel(PanelKind::Settings, Vec::new(), max_h), t)
        })
    }

    pub fn gear_ref(&self) -> Option<&GearPanel> {
        self.settings.as_ref()?.gear.as_ref()
    }

    pub fn gear_mut(&mut self) -> Option<&mut GearPanel> {
        self.settings.as_mut()?.gear.as_mut()
    }

    pub fn gear_max_height_dip(&self) -> f32 {
        let bar = self.bar_rect_px();
        gear_max_height(self.client_dip().1, bar.y / self.scale, 0.0)
    }

    /// Anchored bottom-right, `GEAR_GAP` (12 DIP) above the bar top and aligned to the bar's right edge.
    pub fn gear_rect_px(&self) -> Rect {
        let s = self.scale;
        let h = self.gear_ref().map_or(0.0, |g| g.height());
        let bar = self.bar_rect_px();
        let bar = Rect::new(bar.x / s, bar.y / s, bar.w / s, bar.h / s);
        let r = gear_rect(self.client_dip().0, bar, 0.0, h);
        Rect::new(
            (r.x * s).round(),
            (r.y * s).round(),
            (r.w * s).round(),
            (r.h * s).round(),
        )
    }

    pub fn gear_hit(&self, x_px: i32, y_px: i32) -> Option<Option<Part>> {
        let panel = self.gear_ref()?;
        self.overlay_hit(x_px, y_px, |x, y| panel.hit(x, y))
    }
}
