//! The gear panel of the compositor.

use std::time::Instant;

use crate::draw::SettingsUi;
use crate::draw::Ui;
use crate::draw::gfx::Result;
use crate::menus::menu::MenuState;
use crate::panels::gear::gear_panel::{GearPanel, Part};
use crate::panels::settings::settings_panel::{PanelKind, rows_panel};
use crate::platform::util::Rect;
use crate::theme;

impl Ui {
    pub fn open_gear(
        &mut self,
        state: &MenuState,
        loaded_at: Option<Instant>,
        focus_visible: bool,
    ) -> Result<()> {
        let max_h = self.gear_max_height_dip();
        let panel = GearPanel::new(state, max_h, loaded_at, focus_visible);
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
        let bar_top = self.bar_rect_px().y / self.scale;
        let max_above_bar = (bar_top - theme::GEAR_GAP - theme::SETTINGS_INSET).max(0.0);
        (self.client_dip().1 * theme::GEAR_MAX_H_FRACTION).min(max_above_bar)
    }

    /// Anchored bottom-right, `GEAR_GAP` (12 DIP) above the bar top and aligned to the bar's right edge.
    pub fn gear_rect_px(&self) -> Rect {
        let s = self.scale;
        let w = theme::GEAR_W;
        let h = self.gear_ref().map_or(0.0, |g| g.height());
        let bar = self.bar_rect_px();
        let bar_right = bar.right() / s;
        let bar_top = bar.y / s;
        let client_w = self.client_dip().0;
        let inset = theme::SETTINGS_INSET;
        let x = (bar_right - w).clamp(inset, (client_w - inset - w).max(inset));
        let y = (bar_top - theme::GEAR_GAP - h).max(inset);
        Rect::new(
            (x * s).round(),
            (y * s).round(),
            (w * s).round(),
            (h * s).round(),
        )
    }

    pub fn gear_hit(&self, x_px: i32, y_px: i32) -> Option<Option<Part>> {
        let panel = self.gear_ref()?;
        self.overlay_hit(x_px, y_px, |x, y| panel.hit(x, y))
    }
}
