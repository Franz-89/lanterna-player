//! The pointer and the keys of the photo editor: over the panel, over the picture beside it, and the shortcuts.

use lanterna_core::input::Platform;
use lanterna_core::panels::photo_edit::{
    EditFlow, EditHold, EditKey, EditKeyDown, EditPanel, KEY_RUN, KeyUse, PartId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetCapture, VIRTUAL_KEY, VK_DELETE};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use crate::app::{App, Drag, TIMER_EDIT_KEYS, TIMER_EDIT_TIP};
use crate::input::{Mods, key_of};
use crate::panels::overlay_input::wheel_offset;
use crate::theme;
use crate::window::wndproc::set_edit_cursor;

/// A key of the keyboard as the editor takes it.
fn key_down(vk: u16, mods: Mods, repeat: bool) -> EditKeyDown {
    EditKeyDown {
        key: key_of(VIRTUAL_KEY(vk), mods),
        delete: vk == VK_DELETE.0,
        mods,
        repeat,
    }
}

impl App {
    /// The point in the coordinates of the panel, and whether it is on the panel.
    fn edit_local(&self, x: i32, y: i32) -> ((f32, f32), bool) {
        self.ui.as_ref().map_or(((-1.0, -1.0), false), |ui| {
            let on = ui.settings_rect_px().contains(x as f32, y as f32);
            (ui.overlay_local_point(x, y), on)
        })
    }

    /// The controls of the app over the picture come before the editor.
    fn over_controls(&self, x: i32, y: i32) -> bool {
        let over_bar = self.controls_visible && self.ui.as_ref().is_some_and(|u| u.over_bar(x, y));
        over_bar || self.hit(x, y).is_some()
    }

    fn edit_hold(&self) -> Option<EditHold> {
        self.photo_edit.open.as_ref().and_then(|e| e.flow.hold())
    }

    fn capture_for_editor(&self) {
        // SAFETY: capturing the mouse for our own window.
        unsafe {
            SetCapture(self.hwnd);
        }
    }

    /// Returns true when the move belongs to the editor alone.
    pub(crate) fn edit_pointer_move(&mut self, x: i32, y: i32) -> bool {
        let ((px, py), on_panel) = self.edit_local(x, y);
        match self.edit_hold() {
            Some(EditHold::Panel) => {
                return self.edit_step(|f, p| f.pointer_move(p, px, py, on_panel).1);
            }
            Some(EditHold::Picture) => {
                let (x, y) = (f64::from(x), f64::from(y));
                return self.edit_step(|f, p| f.picture_move(p, x, y));
            }
            None => {}
        }
        let busy = self.drag != Drag::None
            || self.press.is_some()
            || self.pressed.is_some()
            || self.image_pan.is_some();
        if busy {
            return false;
        }
        self.set_edit_hover((px, py), on_panel);
        self.sync_edit_cursor();
        if on_panel {
            self.set_hover(None);
            self.update_tooltip();
        }
        on_panel
    }

    fn set_edit_hover(&mut self, (x, y): (f32, f32), on_panel: bool) {
        let Some((flow, panel)) = self.edit_parts() else {
            return;
        };
        // Nothing is held, so it asks for nothing.
        let (changed, _) = flow.pointer_move(panel, x, y, on_panel);
        let part = flow.hovered();
        // Most moves change nothing that is painted.
        if changed {
            self.dirty_settings = true;
            self.wait_for_edit_tip(part);
        }
    }

    /// Returns true when the press belongs to the editor.
    pub(crate) fn edit_button_down(&mut self, x: i32, y: i32, double_click: bool) -> bool {
        self.wait_for_edit_tip(None);
        let ((px, py), on_panel) = self.edit_local(x, y);
        if on_panel {
            self.capture_for_editor();
            return self.edit_step(|f, p| f.pointer_down(p, px, py, double_click));
        }
        if self.over_controls(x, y) {
            return false;
        }
        let mut taken = false;
        self.edit_step(|f, p| {
            let (took, todo) = f.picture_down(p, f64::from(x), f64::from(y));
            taken = took;
            todo
        });
        if taken {
            self.capture_for_editor();
        }
        taken
    }

    /// Returns true when the button had been pressed on the editor.
    pub(crate) fn edit_button_up(&mut self, x: i32, y: i32) -> bool {
        let ((px, py), _) = self.edit_local(x, y);
        self.edit_hold().is_some() && self.edit_step(|f, p| f.pointer_up(p, px, py))
    }

    pub(crate) fn edit_capture_lost(&mut self) {
        if self.edit_hold().is_some() {
            self.edit_step(EditFlow::pointer_cancel);
        }
    }

    pub(crate) fn edit_pointer_left(&mut self) {
        if self.editing() && self.edit_hold().is_none() {
            self.set_edit_hover((-1.0, -1.0), false);
        }
    }

    /// Scrolls the panel when the pointer is on it. Returns whether it was: elsewhere the wheel zooms the picture.
    pub(crate) fn edit_wheel(&mut self, delta: i32) -> bool {
        let (_, on_panel) = self.edit_local(self.mouse.0, self.mouse.1);
        on_panel
            && self.edit_input(|p| {
                p.wheel(wheel_offset(delta));
                Vec::new()
            })
    }

    /// The keys of the editor; everything else keeps its normal meaning.
    pub(crate) fn edit_key(&mut self, vk: u16, mods: Mods, repeat: bool) -> bool {
        if self.edit_panel().is_none() {
            return false;
        }
        self.wait_for_edit_tip(None);
        let before = self.edit_heard();
        let Some((flow, panel)) = self.edit_parts() else {
            return false;
        };
        let (used, todo) = flow.key(panel, Platform::Windows, key_down(vk, mods, repeat));
        // Before the rest, which may open another panel with the keyboard on it.
        if used == KeyUse::Panel {
            self.focus_clear();
        }
        self.edit_apply(todo, before);
        if used == KeyUse::Panel {
            self.end_key_run_later();
        }
        used != KeyUse::Unused
    }

    /// Alt with an arrow key, which Windows sends apart: it resizes the crop frame.
    pub fn edit_alt_key(&mut self, vk: u16, repeat: bool) -> bool {
        let key = EditKey::of(Platform::Windows, key_down(vk, Mods::default(), repeat));
        let taken = self.editing()
            && key.is_some_and(EditKey::is_arrow)
            && self.edit_key(vk, Self::mods(), repeat);
        if taken {
            self.activity();
            self.flush();
        }
        taken
    }

    /// A run of key presses on one part is one step to undo: it ends a moment after the last key.
    fn end_key_run_later(&mut self) {
        // SAFETY: plain timer calls on our own window; setting it again starts the wait anew.
        unsafe {
            if self.edit_panel().is_some_and(EditPanel::settles) {
                let wait = KEY_RUN.as_millis() as u32;
                SetTimer(Some(self.hwnd), TIMER_EDIT_KEYS, wait, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_EDIT_KEYS);
            }
        }
    }

    pub fn on_edit_keys_timer(&mut self) {
        // SAFETY: plain timer call on our own window.
        let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_EDIT_KEYS) };
        if self.edit_panel().is_some_and(EditPanel::settles) {
            self.edit_input(EditPanel::settle);
        }
        self.flush();
    }

    /// Hides the name that shows, and shows the one of `part` after a moment.
    fn wait_for_edit_tip(&mut self, part: Option<PartId>) {
        let part = part.filter(|id| {
            self.edit_panel()
                .is_some_and(|p| p.parts().iter().any(|v| v.id == *id && v.may_need_tip()))
        });
        let Some(editing) = &mut self.photo_edit.open else {
            return;
        };
        if editing.tip_for.is_none() && part.is_none() {
            return;
        }
        editing.tip_for = part;
        // SAFETY: plain timer calls on our own window.
        unsafe {
            if part.is_some() {
                let wait = theme::BAR_TOOLTIP_DELAY.as_millis() as u32;
                SetTimer(Some(self.hwnd), TIMER_EDIT_TIP, wait, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_EDIT_TIP);
            }
        }
        self.show_edit_tip(None);
    }

    fn show_edit_tip(&mut self, part: Option<PartId>) {
        if let Some(edit) = self.ui.as_mut().and_then(|ui| ui.edit_mut())
            && edit.tip != part
        {
            edit.tip = part;
            self.dirty_settings = true;
        }
    }

    pub fn on_edit_tip_timer(&mut self) {
        // SAFETY: plain timer call on our own window.
        let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_EDIT_TIP) };
        let part = self.photo_edit.open.as_ref().and_then(|e| e.tip_for);
        self.show_edit_tip(part);
        self.flush();
    }

    /// The pointer over the picture has the shape of what it would take hold of.
    pub(super) fn sync_edit_cursor(&self) {
        let (x, y) = self.mouse;
        let free = match self.edit_hold() {
            Some(EditHold::Panel) => false,
            Some(EditHold::Picture) => true,
            None => self.mouse_inside && !self.edit_local(x, y).1 && !self.over_controls(x, y),
        };
        let cursor = self
            .edit_panel()
            .filter(|_| free)
            .and_then(|p| p.picture_cursor(f64::from(x), f64::from(y)));
        set_edit_cursor(cursor);
    }
}
