//! Playlist commands and input for the shared glass overlay.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_SPACE,
    VK_TAB, VK_UP,
};

use lanterna_core::panels::playlist::Outcome;

use crate::app::App;
use crate::draw::Ui;
use crate::input::Mods;
use crate::panels::overlay::OverlayKind;
use crate::panels::overlay_input::OverlayModel;
use crate::panels::playlist::playlist_panel::{PanelKey, Part, PlaylistPanel};
use crate::strings::Key;
use crate::video::engine::step_outcome;

impl OverlayModel for PlaylistPanel {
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
    pub(crate) fn toggle_playlist(&mut self) {
        if self.playlist_open {
            self.close_settings();
        } else {
            self.open_playlist();
        }
    }

    pub(crate) fn open_playlist(&mut self) {
        if self.playlist_open
            || self.win.is_pip()
            || self.ui.is_none()
            || !self.has_media
            || self.loading
        {
            return;
        }
        let Some(list) = self
            .engine
            .player()
            .and_then(|p| p.playlist())
            .filter(|list| !list.items().is_empty())
        else {
            return;
        };
        if self.leave_editor_for(App::open_playlist) {
            return;
        }
        let (items, index) = (list.items().to_vec(), list.index());
        self.show_overlay(OverlayKind::Playlist, |app| {
            app.with_ui(|ui| ui.open_playlist(items, index))
        });
    }

    pub(crate) fn sync_playlist(&mut self) {
        self.shuffled = self.engine.is_shuffled();
        if !self.playlist_open {
            self.folder = self.engine.folder_position();
            return;
        }
        let Some(list) = self.engine.player().and_then(|p| p.playlist()) else {
            return;
        };
        self.folder = Some((list.index(), list.items().len()));
        if let Some(panel) = self.playlist_model() {
            let held = panel.pressed.is_some();
            if panel.replace(list.items().to_vec(), list.index()) {
                if held && panel.pressed.is_none() {
                    // SAFETY: the previous row held capture for our window.
                    unsafe {
                        let _ = ReleaseCapture();
                    }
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
                let Some(path) = self
                    .playlist_ref()
                    .and_then(|panel| panel.path(index))
                    .map(ToOwned::to_owned)
                else {
                    return false;
                };
                if self.playlist_ref().is_some_and(|p| p.current == index) {
                    return true;
                }
                self.clear_ab_loop();
                let at_eof = self.st.eof_reached;
                // The file that is going must not take more commands (the phone's) until the new
                // one has loaded or nothing loads.
                self.stepping = true;
                let events = std::sync::Arc::clone(&self.events);
                self.engine.run("jump to playlist item", move |p| {
                    let moved = p.play_playlist_item(index, &path);
                    if let Some(event) = step_outcome(&moved) {
                        events.push(event);
                    }
                    match moved {
                        Ok(true) if at_eof => p.set_paused(false),
                        Ok(_) => Ok(()),
                        Err(e) => {
                            events.push(crate::video::engine::CoreEvent::Notice(
                                Key::ErrorOpen,
                                lanterna_core::controls::notice::Severity::Error,
                            ));
                            Err(e)
                        }
                    }
                });
            }
        }
        true
    }

    pub(crate) fn playlist_hover(&mut self, x: i32, y: i32) {
        self.overlay_hover(x, y, Ui::playlist_hit, Self::playlist_model);
    }

    pub(crate) fn playlist_button_down(&mut self, x: i32, y: i32) -> bool {
        if let Some(panel) = self.playlist_model() {
            panel.focus_visible = false;
        }
        self.dirty_settings = true;
        self.overlay_press(x, y, Ui::playlist_hit, Self::playlist_model)
    }

    pub(crate) fn playlist_button_up(&mut self, x: i32, y: i32) -> bool {
        let Some((part, still_over)) =
            self.overlay_release(x, y, Ui::playlist_hit, Self::playlist_model)
        else {
            return false;
        };
        if still_over {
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
    pub(crate) fn release_panel_capture(&mut self) {
        let Some(ui) = self.ui.as_mut() else { return };
        let held = if self.about_open {
            ui.about_mut().is_some_and(|m| m.pressed.take().is_some())
        } else if self.shortcuts_open {
            ui.shortcuts_mut()
                .is_some_and(|m| m.pressed.take().is_some())
        } else if self.convert_open {
            ui.convert_mut().is_some_and(|m| m.pressed.take().is_some())
        } else if self.gear_open {
            ui.gear_mut().is_some_and(|m| m.pressed.take().is_some())
        } else {
            ui.settings
                .as_mut()
                .is_some_and(|s| s.model.pressed.take().is_some())
        };
        if held {
            // SAFETY: the replaced panel held capture for our window.
            unsafe {
                let _ = ReleaseCapture();
            }
            self.ignore_next_up = true;
        }
    }

    pub(crate) fn release_playlist_capture(&mut self) {
        if self.playlist_open
            && self
                .playlist_model()
                .is_some_and(|p| p.pressed.take().is_some())
        {
            // SAFETY: the playlist held capture for our window.
            unsafe {
                let _ = ReleaseCapture();
            }
            self.ignore_next_up = true;
        }
    }

    pub(crate) fn playlist_capture_lost(&mut self) {
        self.overlay_capture_lost(Self::playlist_model);
    }

    pub(crate) fn playlist_wheel(&mut self, delta: i32) -> bool {
        let over = self.overlay_wheel(delta, Ui::playlist_hit, Self::playlist_model);
        if over {
            self.playlist_hover(self.mouse.0, self.mouse.1);
        }
        over
    }

    pub(crate) fn playlist_key(&mut self, vk: u16, mods: Mods, repeat: bool) -> bool {
        if mods.primary || mods.alt {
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
            v if v == VK_TAB.0 => PanelKey::Tab {
                backwards: mods.shift,
            },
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
        match self.playlist_model().map(|panel| panel.key(key)) {
            Some(Outcome::Play(index)) => {
                self.playlist_activate(Part::File(index));
            }
            Some(Outcome::Close) => self.close_settings(),
            _ => {}
        }
        self.dirty_settings = true;
        self.notify_focus_changed();
        true
    }
}
