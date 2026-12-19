//! Playlist commands and input for the shared glass overlay.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_SPACE, VK_TAB, VK_UP,
};

use crate::app::App;
use crate::panels::settings::settings_ui::WHEEL_STEP;
use crate::input::Mods;
use crate::strings::Key;
use crate::theme;
use crate::draw::anim::Target;
use crate::panels::playlist::playlist_panel::{PanelKey, Part, PlaylistPanel};

impl App {
    pub(crate) fn toggle_playlist(&mut self) {
        if self.playlist_open {
            self.close_settings();
        } else {
            self.open_playlist();
        }
    }

    pub(crate) fn open_playlist(&mut self) {
        if self.playlist_open || self.win.is_pip() || self.ui.is_none() || !self.has_media || self.loading {
            return;
        }
        let Some(list) = self.engine.player().and_then(|p| p.playlist()).filter(|list| !list.items().is_empty()) else {
            return;
        };
        self.settings_open = true;
        self.about_open = false;
        self.shortcuts_open = false;
        self.release_panel_capture();
        self.playlist_open = true;
        self.focus_clear();
        self.with_ui(|ui| ui.open_playlist(list.items().to_vec(), list.index()));
        self.set_hover(None);
        self.update_tooltip();
        self.animate(Target::Settings, 1.0, theme::SETTINGS_FADE);
        self.dirty_settings = true;
        self.show_controls();
        self.notify_focus_changed();
        self.flush();
    }

    pub(crate) fn sync_playlist(&mut self) {
        self.shuffled = self.engine.is_shuffled();
        if !self.playlist_open {
            self.folder = self.engine.folder_position();
            return;
        }
        let Some(list) = self.engine.player().and_then(|p| p.playlist()) else { return };
        self.folder = Some((list.index(), list.items().len()));
        if let Some(panel) = self.playlist_model() {
            let held = panel.pressed.is_some();
            if panel.replace(list.items().to_vec(), list.index()) {
                if held && panel.pressed.is_none() {
                    // SAFETY: the previous row held capture for our window.
                    unsafe { let _ = ReleaseCapture(); }
                    self.ignore_next_up = true;
                }
                self.dirty_settings = true;
                crate::a11y::uia::raise_playlist_changed(self.hwnd);
                self.notify_focus_changed();
            }
        }
    }

    pub(crate) fn playlist_ref(&self) -> Option<&PlaylistPanel> {
        self.ui.as_ref()?.playlist_ref()
    }

    pub(crate) fn playlist_model(&mut self) -> Option<&mut PlaylistPanel> {
        self.ui.as_mut()?.playlist_mut()
    }

    pub(crate) fn playlist_activate(&mut self, part: Part) -> bool {
        if !self.playlist_open {
            return false;
        }
        match part {
            Part::Close => self.close_settings(),
            Part::File(index) => {
                let Some(path) = self.playlist_ref().and_then(|panel| panel.path(index)).map(ToOwned::to_owned) else {
                    return false;
                };
                if self.playlist_ref().is_some_and(|p| p.current == index) {
                    return true;
                }
                self.cast_leave_for_new_file();
                self.clear_ab_loop();
                let at_eof = self.st.eof_reached;
                let events = std::sync::Arc::clone(&self.events);
                self.engine.run("jump to playlist item", move |p| {
                    match p.play_playlist_item(index, &path) {
                        Ok(true) if at_eof => p.set_paused(false),
                        Ok(_) => Ok(()),
                        Err(e) => {
                            events.push(crate::video::engine::CoreEvent::Notice(Key::ErrorOpen, lanterna_kit::notice::Severity::Error));
                            Err(e)
                        }
                    }
                });
            }
        }
        true
    }

    pub(crate) fn playlist_hover(&mut self, x: i32, y: i32) {
        let hit = self.ui.as_ref().and_then(|u| u.playlist_hit(x, y)).flatten();
        if let Some(panel) = self.playlist_model()
            && panel.hot != hit && panel.pressed.is_none()
        {
            panel.hot = hit;
            self.dirty_settings = true;
        }
    }

    pub(crate) fn playlist_button_down(&mut self, x: i32, y: i32) -> bool {
        let hit = self.ui.as_ref().and_then(|u| u.playlist_hit(x, y));
        if let Some(panel) = self.playlist_model() {
            panel.focus_visible = false;
        }
        self.dirty_settings = true;
        match hit {
            Some(Some(part)) => {
                if let Some(panel) = self.playlist_model() {
                    panel.pressed = Some(part);
                }
                // SAFETY: capturing the pointer for our own window.
                unsafe { SetCapture(self.hwnd); }
            }
            Some(None) => self.ignore_next_up = true,
            None => {
                self.ignore_next_up = true;
                self.close_settings();
            }
        }
        true
    }

    pub(crate) fn playlist_button_up(&mut self, x: i32, y: i32) -> bool {
        let Some(part) = self.playlist_model().and_then(|p| p.pressed.take()) else { return false };
        // SAFETY: releasing our own capture.
        unsafe { let _ = ReleaseCapture(); }
        let hit = self.ui.as_ref().and_then(|u| u.playlist_hit(x, y)).flatten();
        if hit == Some(part) {
            if let Some(panel) = self.playlist_model() {
                panel.focus_part(part);
                panel.focus_visible = false;
            }
            self.playlist_activate(part);
        }
        self.dirty_settings = true;
        true
    }

    /// Releases a pointer press held by the settings, About or shortcuts panel that the playlist replaces.
    fn release_panel_capture(&mut self) {
        let Some(ui) = self.ui.as_mut() else { return };
        let held = if self.about_open {
            ui.about_mut().is_some_and(|m| m.pressed.take().is_some())
        } else if self.shortcuts_open {
            ui.shortcuts_mut().is_some_and(|m| m.pressed.take().is_some())
        } else {
            ui.settings.as_mut().is_some_and(|s| s.model.pressed.take().is_some())
        };
        if held {
            // SAFETY: the replaced panel held capture for our window.
            unsafe { let _ = ReleaseCapture(); }
            self.ignore_next_up = true;
        }
    }

    pub(crate) fn release_playlist_capture(&mut self) {
        if self.playlist_open && self.playlist_model().is_some_and(|p| p.pressed.take().is_some()) {
            // SAFETY: the playlist held capture for our window.
            unsafe { let _ = ReleaseCapture(); }
            self.ignore_next_up = true;
        }
    }

    pub(crate) fn playlist_capture_lost(&mut self) {
        if let Some(panel) = self.playlist_model() {
            panel.pressed = None;
            self.dirty_settings = true;
        }
    }

    pub(crate) fn playlist_wheel(&mut self, delta: i32) -> bool {
        let over = self.ui.as_ref().is_some_and(|u| u.playlist_hit(self.mouse.0, self.mouse.1).is_some());
        if over && let Some(panel) = self.playlist_model() {
            panel.scroll_by(-(delta.signum() as f32) * WHEEL_STEP);
            self.playlist_hover(self.mouse.0, self.mouse.1);
            self.dirty_settings = true;
        }
        over
    }

    pub(crate) fn playlist_key(&mut self, vk: u16, mods: Mods, repeat: bool) -> bool {
        if mods.ctrl || mods.alt {
            return false;
        }
        let key = match vk {
            v if v == VK_ESCAPE.0 => {
                if !repeat {
                    self.close_settings();
                }
                return true;
            }
            v if v == VK_UP.0 => PanelKey::Line(-1),
            v if v == VK_DOWN.0 => PanelKey::Line(1),
            v if v == VK_PRIOR.0 => PanelKey::Page(-1),
            v if v == VK_NEXT.0 => PanelKey::Page(1),
            v if v == VK_HOME.0 => PanelKey::Home,
            v if v == VK_END.0 => PanelKey::End,
            v if v == VK_TAB.0 => PanelKey::Tab { backwards: mods.shift },
            v if v == VK_RETURN.0 || v == VK_SPACE.0 => {
                // Without the focus ring there is nothing to activate: Space keeps toggling pause.
                if !self.playlist_ref().is_some_and(|panel| panel.focus_visible) {
                    return false;
                }
                PanelKey::Activate
            }
            _ => return false,
        };
        if repeat && matches!(key, PanelKey::Activate | PanelKey::Tab { .. }) {
            return true;
        }
        if let Some(part) = self.playlist_model().and_then(|panel| panel.key(key)) {
            self.playlist_activate(part);
        }
        self.dirty_settings = true;
        self.notify_focus_changed();
        true
    }
}
