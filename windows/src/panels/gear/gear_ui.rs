//! Application side of the gear panel: opening, closing, pointer and keyboard routing, and refresh.

use std::time::Instant;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, VK_BACK, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT,
    VK_SPACE, VK_TAB, VK_UP,
};

use lanterna_core::model3d::ModelLayers;

use crate::a11y::{
    events::{Snapshot, changes},
    uia,
};
use crate::app::App;
use crate::draw::Ui;
use crate::input::Mods;
use crate::menus::menu::SleepMenu;
use crate::panels::gear::gear_panel::{GearKey, GearPanel, Outcome, Part, RefreshResult};
use crate::panels::overlay::OverlayKind;
use crate::panels::overlay_input::{OverlayModel, scroll_key};

#[derive(PartialEq)]
pub(crate) struct GearStatus {
    speed: f64,
    audio: Option<i64>,
    subtitle: Option<i64>,
    secondary: Option<i64>,
    original: Option<i64>,
    chapter: Option<usize>,
    sleep: SleepMenu,
    casting: bool,
    rotation: Option<u32>,
    projection: Option<lanterna_core::ProjectionOverride>,
    is_360: bool,
    slideshow_interval_secs: u32,
    /// The layers a model has on: they change from the keys and the menu while the panel is open.
    model_layers: Option<ModelLayers>,
}

impl OverlayModel for GearPanel {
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
    pub(crate) fn toggle_gear(&mut self, by_keyboard: bool) {
        if self.gear_open {
            self.close_settings();
        } else {
            self.open_gear(by_keyboard);
        }
    }

    pub(crate) fn open_gear(&mut self, by_keyboard: bool) {
        if self.gear_open || self.win.is_pip() || !self.profile.gear || self.ui.is_none() {
            return;
        }
        let Some(load) = self.current_gear_load() else {
            return;
        };
        if self.leave_editor_for(move |app| app.open_gear(by_keyboard)) {
            return;
        }
        // The gear of a model lists its layers: a file with none has nothing to show.
        if self.model_is_open() && self.model_state().is_none_or(|s| s.available.is_empty()) {
            return;
        }
        let state = self.gear_menu_state();
        self.gear_status = Some(self.gear_status());
        self.show_overlay(OverlayKind::Gear, |app| {
            app.with_ui(|ui| ui.open_gear(&state, Some(load), by_keyboard));
            app.sync_bar();
        });
    }

    pub(crate) fn gear_ref(&self) -> Option<&GearPanel> {
        self.ui.as_ref()?.gear_ref()
    }

    pub(crate) fn gear_model(&mut self) -> Option<&mut GearPanel> {
        self.ui.as_mut()?.gear_mut()
    }

    fn current_gear_load(&self) -> Option<Instant> {
        let info = self.info.as_ref()?;
        (self.has_media
            && !self.loading
            && self.events.loaded_at() == Some(info.loaded_at)
            && self.st.path.as_ref() == Some(&info.path))
        .then_some(info.loaded_at)
    }

    fn gear_status(&self) -> GearStatus {
        GearStatus {
            speed: self.st.speed,
            audio: self.st.audio_track,
            subtitle: self.st.subtitle_track,
            secondary: self.st.secondary_subtitle_track,
            original: self.secondary_menu_state().original,
            chapter: self.current_chapter_index(self.playback_view().position),
            sleep: self.sleep_menu_state(),
            casting: self.cast_active(),
            rotation: self.file_prefs.rotation,
            projection: self.proj_choice,
            is_360: self.is_360(),
            slideshow_interval_secs: self.settings.slideshow_interval_secs,
            model_layers: self.model_state().map(|s| s.layers),
        }
    }

    pub(crate) fn refresh_gear_if_changed(&mut self) {
        if self.gear_open && self.gear_load_is_current() {
            let status = self.gear_status();
            if self.gear_status.as_ref() != Some(&status) {
                self.gear_status = Some(status);
                self.update_gear();
            }
        }
    }

    /// Track-list and language changes can change labels even with the same selected IDs.
    pub(crate) fn refresh_gear(&mut self) {
        if self.gear_open && self.gear_load_is_current() {
            self.gear_status = Some(self.gear_status());
            self.update_gear();
        }
    }

    fn gear_load_is_current(&mut self) -> bool {
        let load = self.current_gear_load();
        if self.gear_ref().is_some_and(|panel| !panel.is_stale(load)) {
            true
        } else {
            self.close_settings();
            false
        }
    }

    fn gear_snapshots(&mut self) -> Vec<Snapshot> {
        if uia::clients_are_listening() {
            self.uia_names()
        } else {
            Vec::new()
        }
    }

    fn gear_changed(&mut self, before: &[Snapshot], structure_changed: bool) {
        self.dirty_settings = true;
        if structure_changed {
            uia::raise_gear_changed(self.hwnd);
        }
        if !before.is_empty() {
            let after = self.uia_names();
            self.uia_raise(&changes(before, &after));
        }
    }

    fn update_gear(&mut self) {
        let before = self.gear_snapshots();
        self.refresh_gear_rows(&before);
    }

    /// Rebuilds the rows of the open page from the player's state; `before` is what a screen reader knew.
    fn refresh_gear_rows(&mut self, before: &[Snapshot]) {
        let focus = self.uia_focus();
        let had_press = self.gear_ref().is_some_and(|g| g.pressed.is_some());
        let state = self.gear_menu_state();
        let result = self
            .gear_model()
            .map_or(RefreshResult::Unchanged, |g| g.refresh(&state));
        if had_press && self.gear_ref().is_some_and(|g| g.pressed.is_none()) {
            self.release_gear_mouse();
        }
        if result != RefreshResult::Unchanged {
            self.gear_changed(before, result == RefreshResult::StructureChanged);
            if self.uia_focus() != focus {
                self.notify_focus_changed();
            }
        }
    }

    /// Mouse, keyboard and UIA share the same model activation and load check.
    pub(crate) fn gear_input(
        &mut self,
        input: impl FnOnce(&mut GearPanel, &crate::menus::menu::MenuState) -> Outcome,
    ) -> bool {
        if !self.gear_open || !self.gear_load_is_current() {
            return false;
        }
        let state = self.gear_menu_state();
        let before = self.gear_snapshots();
        let focus = self.uia_focus();
        let had_press = self.gear_ref().is_some_and(|g| g.pressed.is_some());
        let Some(outcome) = self.gear_model().map(|g| input(g, &state)) else {
            return false;
        };
        if had_press && self.gear_ref().is_some_and(|g| g.pressed.is_none()) {
            self.release_gear_mouse();
        }
        self.dirty_settings = true;
        match outcome {
            Outcome::None => {
                if self.uia_focus() != focus {
                    self.notify_focus_changed();
                }
            }
            Outcome::Close => self.close_settings(),
            Outcome::Navigated => {
                self.gear_changed(&before, true);
                self.notify_focus_changed();
            }
            Outcome::Switch(action) => {
                // The panel stays: the action runs, then the rows are rebuilt in place (the focus stays on
                // the row, and a screen reader hears the new state).
                let load = self.gear_ref().and_then(|g| g.loaded_at);
                if load.is_some() && self.current_gear_load() == load {
                    self.on_menu_action(action);
                    self.refresh_gear_rows(&before);
                }
            }
            Outcome::Pick(action) => {
                let load = self.gear_ref().and_then(|g| g.loaded_at);
                self.close_settings();
                if load.is_some() && self.current_gear_load() == load {
                    self.subtitle_sync.menu_file = load;
                    self.on_menu_action(action);
                }
            }
        }
        true
    }

    pub(crate) fn gear_click(&mut self, part: Part) -> bool {
        self.gear_input(|panel, state| panel.click(part, state))
    }

    fn release_gear_mouse(&mut self) {
        // SAFETY: release capture only when this window still owns it.
        unsafe {
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
        }
        self.ignore_next_up = true;
    }

    pub(crate) fn release_gear_capture(&mut self) {
        if self.gear_open
            && self
                .gear_model()
                .is_some_and(|g| g.pressed.take().is_some())
        {
            self.release_gear_mouse();
        }
    }

    pub(crate) fn gear_hover(&mut self, x: i32, y: i32) {
        self.overlay_hover(x, y, Ui::gear_hit, Self::gear_model);
    }

    pub(crate) fn gear_button_down(&mut self, x: i32, y: i32) -> bool {
        if let Some(panel) = self.gear_model() {
            panel.focus_visible = false;
        }
        self.dirty_settings = true;
        self.overlay_press(x, y, Ui::gear_hit, Self::gear_model)
    }

    pub(crate) fn gear_button_up(&mut self, x: i32, y: i32) -> bool {
        let Some((part, still_over)) = self.overlay_release(x, y, Ui::gear_hit, Self::gear_model)
        else {
            return false;
        };
        self.dirty_settings = true;
        if still_over {
            self.gear_click(part);
        }
        true
    }

    pub(crate) fn gear_capture_lost(&mut self) {
        self.overlay_capture_lost(Self::gear_model);
    }

    pub(crate) fn gear_wheel(&mut self, delta: i32) -> bool {
        let over = self.overlay_wheel(delta, Ui::gear_hit, Self::gear_model);
        if over {
            self.gear_hover(self.mouse.0, self.mouse.1);
        }
        over
    }

    pub(crate) fn gear_key(&mut self, vk: u16, mods: Mods, repeat: bool) -> bool {
        if mods.primary || mods.alt {
            return false;
        }
        let key = match vk {
            v if v == VK_ESCAPE.0 => {
                if repeat {
                    return true;
                }
                GearKey::Escape
            }
            v if v == VK_BACK.0 => {
                if repeat {
                    return true;
                }
                GearKey::Back
            }
            v if v == VK_LEFT.0 => GearKey::Left,
            v if v == VK_RIGHT.0 => {
                if repeat {
                    return true;
                }
                GearKey::Right
            }
            v if v == VK_UP.0 => GearKey::Up,
            v if v == VK_DOWN.0 => GearKey::Down,
            v if v == VK_TAB.0 => {
                if repeat {
                    return true;
                }
                GearKey::Tab {
                    backwards: mods.shift,
                }
            }
            v if v == VK_RETURN.0 || v == VK_SPACE.0 => {
                if repeat {
                    return true;
                }
                GearKey::Activate
            }
            _ => match scroll_key(vk) {
                Some(scroll) => GearKey::Scroll(scroll),
                None => return false,
            },
        };
        self.gear_input(|panel, state| panel.key(key, state));
        true
    }
}
