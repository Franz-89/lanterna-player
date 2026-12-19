//! The keyboard shortcuts panel (F1) on the application side: it shares the overlay slot with the
//! settings and the About panel, so opening one closes the others. The panel is built when it is
//! first asked for, never at startup.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_HOME, VK_LEFT, VK_NEXT, VK_OEM_COMMA, VK_PRIOR, VK_RETURN,
    VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
};

use crate::app::App;
use crate::panels::settings::settings_ui::WHEEL_STEP;
use crate::input::Mods;
use crate::theme;
use crate::draw::anim::Target;
use crate::panels::settings::settings_panel::PanelKey;
use crate::panels::shortcuts::shortcuts_panel::{Outcome, Part, Scroll, ShortcutsPanel};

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
        self.settings_open = true;
        self.about_open = false;
        self.shortcuts_open = true;
        self.release_playlist_capture();
        self.playlist_open = false;
        self.focus_clear();
        self.with_ui(|ui| ui.open_shortcuts());
        self.set_hover(None);
        self.update_tooltip();
        self.animate(Target::Settings, 1.0, theme::SETTINGS_FADE);
        self.dirty_settings = true;
        self.show_controls();
        self.flush();
    }

    fn shortcuts_model(&mut self) -> Option<&mut ShortcutsPanel> {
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
        let hit = self.ui.as_ref().and_then(|u| u.shortcuts_hit(x, y)).flatten();
        let pressed = self.shortcuts_model().is_some_and(|m| m.pressed.is_some());
        if let Some(m) = self.shortcuts_model()
            && m.hot != hit
            && !pressed
        {
            m.hot = hit;
            self.dirty_settings = true;
        }
    }

    pub(crate) fn shortcuts_button_down(&mut self, x: i32, y: i32) -> bool {
        match self.ui.as_ref().and_then(|u| u.shortcuts_hit(x, y)) {
            None => {
                // A click outside dismisses the panel and does nothing else.
                self.ignore_next_up = true;
                self.close_settings();
            }
            Some(None) => self.ignore_next_up = true,
            Some(Some(part)) => {
                if let Some(m) = self.shortcuts_model() {
                    m.pressed = Some(part);
                }
                self.dirty_settings = true;
                // SAFETY: capturing the mouse for our own window.
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
        }
        true
    }

    pub(crate) fn shortcuts_button_up(&mut self, x: i32, y: i32) -> bool {
        let Some(part) = self.shortcuts_model().and_then(|m| m.pressed.take()) else {
            return false;
        };
        // SAFETY: releasing our own capture.
        unsafe {
            let _ = ReleaseCapture();
        }
        let still_over = self.ui.as_ref().and_then(|u| u.shortcuts_hit(x, y)).flatten() == Some(part);
        self.dirty_settings = true;
        if still_over {
            self.shortcuts_click(part);
        }
        true
    }

    pub(crate) fn shortcuts_capture_lost(&mut self) {
        if let Some(m) = self.shortcuts_model() {
            m.pressed = None;
            self.dirty_settings = true;
        }
    }

    pub(crate) fn shortcuts_wheel(&mut self, delta: i32) -> bool {
        let over = self.ui.as_ref().is_some_and(|u| u.shortcuts_hit(self.mouse.0, self.mouse.1).is_some());
        if over && let Some(m) = self.shortcuts_model() {
            m.scroll_by(-(delta.signum() as f32) * WHEEL_STEP);
            self.dirty_settings = true;
        }
        over
    }

    pub(crate) fn shortcuts_key(&mut self, vk: u16, mods: Mods) -> bool {
        let key = match vk {
            v if v == VK_TAB.0 => PanelKey::Tab { backwards: mods.shift },
            v if v == VK_LEFT.0 => PanelKey::Left,
            v if v == VK_RIGHT.0 => PanelKey::Right,
            v if v == VK_UP.0 => PanelKey::Up,
            v if v == VK_DOWN.0 => PanelKey::Down,
            v if v == VK_SPACE.0 || v == VK_RETURN.0 => {
                // Only the focused Close button may be activated; without the ring the key does nothing.
                if !self.shortcuts_ref().is_some_and(|m| m.focus_visible) {
                    return true;
                }
                PanelKey::Activate
            }
            v if v == VK_ESCAPE.0 || (v == VK_F1.0 && !mods.ctrl && !mods.alt) => {
                self.close_settings();
                return true;
            }
            v if v == VK_OEM_COMMA.0 && mods.ctrl => {
                // The settings take the overlay over.
                self.open_settings();
                return true;
            }
            v if v == VK_PRIOR.0 || v == VK_NEXT.0 || v == VK_HOME.0 || v == VK_END.0 => {
                let scroll = match v {
                    x if x == VK_PRIOR.0 => Scroll::Page(-1),
                    x if x == VK_NEXT.0 => Scroll::Page(1),
                    x if x == VK_HOME.0 => Scroll::Home,
                    _ => Scroll::End,
                };
                if let Some(m) = self.shortcuts_model() {
                    m.scroll_key(scroll);
                }
                self.dirty_settings = true;
                return true;
            }
            _ => return false,
        };
        if mods.ctrl || mods.alt {
            return false;
        }
        if let Some(outcome) = self.shortcuts_model().map(|m| m.key(key)) {
            self.shortcuts_outcome(outcome);
        }
        self.notify_focus_changed();
        true
    }
}
