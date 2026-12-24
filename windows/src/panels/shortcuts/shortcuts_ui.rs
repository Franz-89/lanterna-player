//! The keyboard shortcuts panel (F1) on the application side: it shares the overlay slot with the
//! settings and the About panel, so opening one closes the others. The panel is built when it is
//! first asked for, never at startup.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_ESCAPE, VK_F1, VK_OEM_COMMA, VK_RETURN, VK_SPACE,
};

use crate::app::App;
use crate::draw::Ui;
use crate::input::Mods;
use crate::panels::overlay::OverlayKind;
use crate::panels::overlay_input::{OverlayModel, nav_key, scroll_key};
use crate::panels::shortcuts::shortcuts_panel::{Outcome, Part, ShortcutsPanel};
use lanterna_core::media::profile::KeyScope;

impl OverlayModel for ShortcutsPanel {
    type Part = Part;
    fn hot_mut(&mut self) -> &mut Option<Part> {
        &mut self.hot
    }
    fn pressed_mut(&mut self) -> &mut Option<Part> {
        &mut self.pressed
    }
    fn wheel_scroll(&mut self, delta: f32) {
        self.scroll_by(delta);
    }
}

impl App {
    /// F1: opens the panel, or closes it when it is already shown.
    pub(crate) fn toggle_shortcuts(&mut self) {
        if self.settings_open && self.shortcuts_open {
            self.close_settings();
        } else {
            self.open_shortcuts();
        }
    }

    pub(super) fn open_shortcuts(&mut self) {
        if (self.settings_open && self.shortcuts_open) || self.win.is_pip() || self.ui.is_none() {
            return;
        }
        if self.leave_editor_for(App::open_shortcuts) {
            return;
        }
        let model_open = self.shortcuts_for_model();
        self.show_overlay(OverlayKind::Shortcuts, |app| {
            app.with_ui(|ui| ui.open_shortcuts(model_open))
        });
    }

    /// The open file is a 3D model: the panel lists the shortcuts that act on it.
    pub(crate) fn shortcuts_for_model(&self) -> bool {
        KeyScope::for_state(self.has_media, self.profile) == KeyScope::Model
    }

    pub(super) fn shortcuts_model(&mut self) -> Option<&mut ShortcutsPanel> {
        self.ui.as_mut().and_then(|u| u.shortcuts_mut())
    }

    pub(crate) fn shortcuts_ref(&self) -> Option<&ShortcutsPanel> {
        self.ui.as_ref().and_then(|u| u.shortcuts_ref())
    }

    /// Performs what the panel asked for.
    fn shortcuts_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::None => {}
            Outcome::Close => self.close_settings(),
        }
        self.dirty_settings = true;
    }

    pub(crate) fn shortcuts_click(&mut self, part: Part) -> bool {
        if !self.shortcuts_open {
            return false;
        }
        let Some(outcome) = self.shortcuts_model().map(|m| m.click(part)) else {
            return false;
        };
        self.shortcuts_outcome(outcome);
        true
    }

    pub(crate) fn shortcuts_hover(&mut self, x: i32, y: i32) {
        self.overlay_hover(x, y, Ui::shortcuts_hit, Self::shortcuts_model);
    }

    pub(crate) fn shortcuts_button_down(&mut self, x: i32, y: i32) -> bool {
        self.overlay_press(x, y, Ui::shortcuts_hit, Self::shortcuts_model)
    }

    pub(crate) fn shortcuts_button_up(&mut self, x: i32, y: i32) -> bool {
        let Some((part, still_over)) =
            self.overlay_release(x, y, Ui::shortcuts_hit, Self::shortcuts_model)
        else {
            return false;
        };
        self.dirty_settings = true;
        if still_over {
            self.shortcuts_click(part);
        }
        true
    }

    pub(crate) fn shortcuts_capture_lost(&mut self) {
        self.overlay_capture_lost(Self::shortcuts_model);
    }

    pub(crate) fn shortcuts_wheel(&mut self, delta: i32) -> bool {
        self.overlay_wheel(delta, Ui::shortcuts_hit, Self::shortcuts_model)
    }

    pub(crate) fn shortcuts_key(&mut self, vk: u16, mods: Mods) -> bool {
        let key = match vk {
            v if (v == VK_SPACE.0 || v == VK_RETURN.0)
                && !self.shortcuts_ref().is_some_and(|m| m.focus_visible) =>
            {
                // Only the focused Close button may be activated; without the ring the key does nothing.
                return true;
            }
            v if v == VK_ESCAPE.0 || (v == VK_F1.0 && !mods.primary && !mods.alt) => {
                self.close_settings();
                return true;
            }
            v if v == VK_OEM_COMMA.0 && mods.primary => {
                // The settings take the overlay over.
                self.open_settings();
                return true;
            }
            _ => {
                if let Some(scroll) = scroll_key(vk) {
                    if let Some(m) = self.shortcuts_model() {
                        m.scroll_key(scroll);
                    }
                    self.dirty_settings = true;
                    return true;
                }
                match nav_key(vk, mods) {
                    Some(key) => key,
                    None => return false,
                }
            }
        };
        if mods.primary || mods.alt {
            return false;
        }
        if let Some(outcome) = self.shortcuts_model().map(|m| m.key(key)) {
            self.shortcuts_outcome(outcome);
        }
        self.notify_focus_changed();
        true
    }
}
