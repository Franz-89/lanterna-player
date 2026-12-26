//! The pointer and the keys of the photo editor: over the panel, over the picture beside it, and the shortcuts.

use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::input::Platform;
use lanterna_core::panels::WHEEL_STEP;
use lanterna_core::panels::photo_edit::{
    EditHold, EditKeyDown, EditPanel, KEY_RUN, KeyUse, PartId,
};

use super::geometry::cursor_name;
use crate::app::state::{Drag, Inner, alive};
use crate::input::commands::{mods_of, to_key};
use crate::theme;

/// Where and when the last press on the panel was: a second one near it and soon after is a double click.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LastPress {
    at: Instant,
    x: f32,
    y: f32,
}

/// Whether a press at `(x, y)` that comes `since` after the one at `last` is the second of a double click.
pub(super) fn is_double(
    last: Option<(f32, f32, Duration)>,
    x: f32,
    y: f32,
    within: Duration,
) -> bool {
    last.is_some_and(|(lx, ly, since)| {
        since <= within && (x - lx).abs() <= 8.0 && (y - ly).abs() <= 8.0
    })
}

impl Inner {
    /// The point in the coordinates of the panel, and whether it is on the panel.
    fn edit_local(&self, x: f32, y: f32) -> ((f32, f32), bool) {
        let at = self.panel_at();
        ((x - at.x, y - at.y), at.contains(x, y))
    }

    /// The controls of the app over the picture come before the editor.
    fn over_controls(&self, x: f32, y: f32) -> bool {
        let shown = self.s.borrow().controls_visible;
        (shown && self.bar_rect().contains(x, y)) || self.hit(x, y).is_some()
    }

    pub(super) fn edit_hold(&self) -> Option<EditHold> {
        let edit = self.photo_edit.borrow();
        edit.open.as_ref().and_then(|e| e.flow.hold())
    }

    /// Whether the crop frame is being dragged.
    pub(super) fn edit_framing(&self) -> bool {
        self.edit_hold() == Some(EditHold::Picture)
    }

    /// Hover over the editor. Returns true while the pointer is on the panel.
    pub(crate) fn edit_hover(self: &Rc<Self>, x: f32, y: f32) -> bool {
        let (_, on_panel) = self.edit_local(x, y);
        // A drag has its own path.
        if let Some(hold) = self.edit_hold() {
            return hold == EditHold::Panel;
        }
        let busy = {
            let s = self.s.borrow();
            s.drag != Drag::None || s.pressed.is_some() || s.image_pan.is_some()
        };
        if !busy {
            self.set_edit_hover((x, y), on_panel);
            self.sync_edit_cursor();
        }
        on_panel
    }

    fn set_edit_hover(self: &Rc<Self>, at: (f32, f32), on_panel: bool) {
        let (local, _) = self.edit_local(at.0, at.1);
        let changed = self.with_flow(|flow, panel| {
            // Nothing is held, so nothing is left to do.
            let (changed, _) = flow.pointer_move(panel, local.0, local.1, on_panel);
            (changed, flow.hovered())
        });
        // Most moves change nothing that is painted.
        if let Some((true, part)) = changed {
            self.layer.queue_draw();
            self.wait_for_edit_tip(part);
        }
    }

    /// The pointer left the window.
    pub(crate) fn edit_pointer_left(self: &Rc<Self>) {
        if self.editing() && self.edit_hold().is_none() {
            self.set_edit_hover((-1.0, -1.0), false);
            self.set_edit_cursor(None);
        }
    }

    /// Returns true when the press belongs to the editor.
    pub(crate) fn edit_press(self: &Rc<Self>, gesture: &gtk::GestureDrag, x: f32, y: f32) -> bool {
        self.wait_for_edit_tip(None);
        let (local, on_panel) = self.edit_local(x, y);
        if on_panel {
            let within =
                gtk::Settings::default().map_or(400, |s| s.gtk_double_click_time().max(0) as u64);
            let double = {
                let mut edit = self.photo_edit.borrow_mut();
                let Some(editing) = edit.open.as_mut() else {
                    return false;
                };
                let now = Instant::now();
                let last = editing
                    .last_press
                    .replace(LastPress { at: now, x, y })
                    .map(|l| (l.x, l.y, now.duration_since(l.at)));
                is_double(last, x, y, Duration::from_millis(within))
            };
            gesture.set_state(gtk::EventSequenceState::Claimed);
            self.cancel_click();
            self.edit_do(|flow, panel| ((), flow.pointer_down(panel, local.0, local.1, double)));
            return true;
        }
        if self.on_header(f64::from(x), f64::from(y)) || self.over_controls(x, y) {
            return false;
        }
        let (px, py) = self.image_point((x, y));
        let taken = self.edit_do(|flow, panel| flow.picture_down(panel, px, py)) == Some(true);
        if taken {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            self.cancel_click();
        }
        taken
    }

    /// The pointer moved while the button is down. Returns true when the editor holds it.
    pub(crate) fn edit_drag(self: &Rc<Self>, x: f32, y: f32) -> bool {
        match self.edit_hold() {
            Some(EditHold::Panel) => {
                let (local, _) = self.edit_local(x, y);
                self.edit_do(|flow, panel| {
                    let (_, todo) = flow.pointer_move(panel, local.0, local.1, true);
                    ((), todo)
                });
                true
            }
            Some(EditHold::Picture) => {
                let (px, py) = self.image_point((x, y));
                self.edit_do(|flow, panel| ((), flow.picture_move(panel, px, py)));
                self.sync_edit_cursor();
                true
            }
            None => false,
        }
    }

    /// The button went up. Returns true when it had been pressed on the editor.
    pub(crate) fn edit_release(self: &Rc<Self>, x: f32, y: f32) -> bool {
        let (local, _) = self.edit_local(x, y);
        if self.edit_hold().is_none() {
            return false;
        }
        self.edit_do(|flow, panel| ((), flow.pointer_up(panel, local.0, local.1)));
        self.sync_crop_frame();
        self.sync_edit_cursor();
        true
    }

    /// The gesture was cancelled.
    pub(crate) fn edit_cancel(self: &Rc<Self>) {
        if self.edit_hold().is_some() {
            self.edit_do(|flow, panel| ((), flow.pointer_cancel(panel)));
            self.sync_crop_frame();
        }
    }

    /// Scrolls the panel when the pointer is on it. Returns whether it was: elsewhere the wheel zooms the picture.
    pub(crate) fn edit_wheel(self: &Rc<Self>, delta: f64) -> bool {
        let Some((x, y)) = self.s.borrow().mouse else {
            return false;
        };
        let (_, on_panel) = self.edit_local(x, y);
        if !on_panel {
            return false;
        }
        let by = delta as f32 * WHEEL_STEP;
        self.edit_input(|p| {
            p.wheel(by);
            Vec::new()
        });
        // Another part may now lie under the pointer, which did not move.
        self.edit_hover(x, y);
        true
    }

    /// The keys of the editor; everything else keeps its normal meaning. Returns true when the key was used.
    pub(crate) fn edit_key(
        self: &Rc<Self>,
        key: gdk::Key,
        keycode: u32,
        state: gdk::ModifierType,
        repeat: bool,
    ) -> bool {
        if self.read_edit(|_| ()).is_none() {
            return false;
        }
        let mut mods = mods_of(state);
        self.wait_for_edit_tip(None);
        let core_key = to_key(key, keycode);
        // GTK has a key of its own for Shift+Tab.
        mods.shift |= key == gdk::Key::ISO_Left_Tab;
        let down = EditKeyDown {
            key: core_key,
            delete: matches!(key, gdk::Key::Delete | gdk::Key::KP_Delete),
            mods,
            repeat,
        };
        match self.edit_do(|flow, panel| flow.key(panel, Platform::Linux, down)) {
            Some(KeyUse::Editor) => true,
            Some(KeyUse::Panel) => {
                self.focus_clear();
                self.end_key_run_later();
                true
            }
            Some(KeyUse::Unused) | None => false,
        }
    }

    /// A run of key presses on one part is one step to undo: it ends a moment after the last key.
    fn end_key_run_later(self: &Rc<Self>) {
        let settles = self.read_edit(|e| e.panel.settles()).unwrap_or(false);
        let old = {
            let mut edit = self.photo_edit.borrow_mut();
            edit.open.as_mut().and_then(|e| e.keys_timer.take())
        };
        if let Some(old) = old {
            old.remove();
        }
        if !settles {
            return;
        }
        let weak = Rc::downgrade(self);
        let id =
            glib::timeout_add_local_once(KEY_RUN, move || alive(&weak, |i| i.on_edit_keys_timer()));
        if let Some(editing) = self.photo_edit.borrow_mut().open.as_mut() {
            editing.keys_timer = Some(id);
        } else {
            id.remove();
        }
    }

    fn on_edit_keys_timer(self: &Rc<Self>) {
        if let Some(editing) = self.photo_edit.borrow_mut().open.as_mut() {
            // The source is gone with this call.
            editing.keys_timer = None;
        }
        if self.read_edit(|e| e.panel.settles()).unwrap_or(false) {
            self.edit_input(EditPanel::settle);
        }
    }

    /// Hides the name that shows, and shows the one of `part` after a moment.
    pub(super) fn wait_for_edit_tip(self: &Rc<Self>, part: Option<PartId>) {
        let part = part.filter(|id| {
            self.read_edit(|e| {
                e.panel
                    .parts()
                    .iter()
                    .any(|v| v.id == *id && v.may_need_tip())
            })
            .unwrap_or(false)
        });
        let old = {
            let mut edit = self.photo_edit.borrow_mut();
            let Some(editing) = edit.open.as_mut() else {
                return;
            };
            if editing.tip_for.is_none() && part.is_none() {
                return;
            }
            editing.tip_for = part;
            editing.tip_timer.take()
        };
        if let Some(old) = old {
            old.remove();
        }
        if part.is_some() {
            let weak = Rc::downgrade(self);
            let id = glib::timeout_add_local_once(theme::BAR_TOOLTIP_DELAY, move || {
                alive(&weak, |i| i.on_edit_tip_timer())
            });
            if let Some(editing) = self.photo_edit.borrow_mut().open.as_mut() {
                editing.tip_timer = Some(id);
            } else {
                id.remove();
            }
        }
        self.show_edit_tip(None);
    }

    fn show_edit_tip(&self, part: Option<PartId>) {
        let changed = self
            .with_edit(|edit| std::mem::replace(&mut edit.tip, part) != part)
            .unwrap_or(false);
        if changed {
            self.layer.queue_draw();
        }
    }

    fn on_edit_tip_timer(&self) {
        let part = {
            let mut edit = self.photo_edit.borrow_mut();
            edit.open.as_mut().and_then(|e| {
                e.tip_timer = None;
                e.tip_for
            })
        };
        self.show_edit_tip(part);
    }

    /// The pointer over the picture has the shape of what it would take hold of.
    pub(crate) fn sync_edit_cursor(&self) {
        let mouse = self.s.borrow().mouse;
        let free = match self.edit_hold() {
            Some(EditHold::Panel) => false,
            Some(EditHold::Picture) => true,
            None => {
                self.editing()
                    && mouse
                        .is_some_and(|(x, y)| !self.edit_local(x, y).1 && !self.over_controls(x, y))
            }
        };
        let cursor = mouse.filter(|_| free).and_then(|at| {
            let (px, py) = self.image_point(at);
            self.read_edit(|e| e.panel.picture_cursor(px, py)).flatten()
        });
        self.set_edit_cursor(cursor);
    }

    /// Gives the pointer the shape of `cursor`, or gives it back to the rest of the app.
    pub(crate) fn set_edit_cursor(
        &self,
        cursor: Option<lanterna_core::panels::photo_edit::PictureCursor>,
    ) {
        let changed = std::mem::replace(&mut self.photo_edit.borrow_mut().cursor, cursor) != cursor;
        if !changed {
            return;
        }
        let (hidden, busy) = {
            let s = self.s.borrow();
            (
                s.cursor_hidden,
                s.image_pan.is_some() || self.is_looking() || s.model_drag.is_some(),
            )
        };
        if busy {
            return;
        }
        match cursor {
            Some(c) if !hidden => self.overlay.set_cursor_from_name(Some(cursor_name(c))),
            _ if hidden => self.overlay.set_cursor_from_name(Some("none")),
            _ => self.overlay.set_cursor(None::<&gdk::Cursor>),
        }
    }
}

impl Inner {
    /// A screen reader presses the part the keyboard is on.
    pub(crate) fn edit_activate_focused(self: &Rc<Self>) {
        if let Some(id) = self.read_edit(|e| e.panel.focus()) {
            self.edit_input(|p| p.press(id));
        }
    }

    /// A screen reader sets the value of a slider of the editor. Returns whether it was taken.
    pub(crate) fn edit_set_value(self: &Rc<Self>, id: PartId, value: f64) -> bool {
        let usable = self
            .with_flow(|flow, panel| flow.usable_part(panel, id.code()).is_some())
            .unwrap_or(false);
        usable && self.edit_input(|p| p.set_value(id, value))
    }
}
