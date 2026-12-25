//! Showing and hiding the controls and the cursor, after two idle seconds of playback.

use crate::app::state::Drag;
use crate::app::state::Inner;
use crate::app::state::alive;
use crate::controls::layout;
use crate::draw::anim::Target;
use crate::theme;
use adw::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::controls::{AutoHide, ControlsState};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How often to look again while the controls are in use.
const IN_USE_CHECK: Duration = Duration::from_millis(500);

impl Inner {
    // ------------------------------------------------------------------ visibility

    pub(crate) fn show_controls(self: &Rc<Self>) {
        let (wanted, visible) = {
            let s = self.s.borrow();
            (s.wanted, s.controls_visible)
        };
        if !wanted {
            return;
        }
        if !visible {
            self.s.borrow_mut().controls_visible = true;
            self.apply_controls();
            self.animate(Target::Controls, 1.0, theme::FADE_IN);
        }
        self.schedule_idle();
    }

    fn hide_controls(self: &Rc<Self>) {
        if !self.s.borrow().controls_visible {
            return;
        }
        self.s.borrow_mut().controls_visible = false;
        // Space and Enter must not reach a control that can no longer be seen.
        self.focus_clear();
        self.set_hot(None);
        self.apply_controls();
        self.sync_volume_expand();
        self.animate(Target::Controls, 0.0, theme::FADE_OUT);
    }

    pub(crate) fn show_cursor(&self) {
        let hidden = std::mem::replace(&mut self.s.borrow_mut().cursor_hidden, false);
        if hidden {
            self.overlay.set_cursor(None::<&gdk::Cursor>);
        }
    }

    fn hide_cursor(&self) {
        let hide = {
            let mut s = self.s.borrow_mut();
            let hide = s.mouse.is_some() && !s.cursor_hidden;
            if hide {
                s.cursor_hidden = true;
            }
            hide
        };
        if hide {
            self.overlay.set_cursor_from_name(Some("none"));
        }
    }

    /// Any user activity: the cursor and the controls come back and the idle countdown restarts.
    pub(crate) fn activity(self: &Rc<Self>) {
        self.s.borrow_mut().last_activity = Instant::now();
        self.show_cursor();
        self.show_controls();
        // A timer already armed fires no later than the new countdown needs: `on_idle` looks at
        // `last_activity` and waits the rest, so a stream of pointer events does not re-arm it.
        if self.s.borrow().idle_timer.is_none() {
            self.schedule_idle();
        }
    }

    /// What the controls do now, by the rule of the core.
    fn auto_hide(&self) -> AutoHide {
        let st = self.controller.state();
        let in_use = self.pointer_on_controls() || self.volume_expanded();
        let s = self.s.borrow();
        ControlsState {
            visible: s.controls_visible,
            has_media: s.wanted,
            profile: s.profile,
            paused: st.paused,
            ended: st.eof_reached,
            something_open: s.popover_open || s.panel_open || s.full_question.is_some(),
            screen_reader: self.screen_reader.runs(),
            in_use: in_use
                || s.drag != Drag::None
                || s.pressed.is_some()
                || s.focus.is_some()
                || s.look.is_some()
                || s.orient_pressed
                || s.image_pan.is_some()
                || s.model_drag.is_some(),
            idle: s.last_activity.elapsed(),
        }
        .auto_hide(theme::HIDE_AFTER)
    }

    /// The bar in layer coordinates, within the room the side panel leaves.
    pub(crate) fn bar_rect(&self) -> layout::Rect {
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        self.layer.read(|m| m.bar_rect(w, h))
    }

    fn pointer_on_controls(&self) -> bool {
        let Some((x, y)) = self.s.borrow().mouse else {
            return false;
        };
        let bar = self.bar_rect();
        bar.contains(x, y) || (self.header.is_visible() && y < self.header.height() as f32)
    }

    pub(crate) fn schedule_idle(self: &Rc<Self>) {
        let wait = match self.auto_hide() {
            AutoHide::Stay => None,
            // A pointer resting on the controls keeps them; check again later.
            AutoHide::InUse => Some(IN_USE_CHECK),
            AutoHide::After(wait) => Some(wait),
            AutoHide::Hide => Some(Duration::from_millis(30)),
        };
        let old = self.s.borrow_mut().idle_timer.take();
        if let Some(old) = old {
            old.remove();
        }
        if let Some(wait) = wait {
            self.arm_idle(wait);
        }
    }

    fn arm_idle(self: &Rc<Self>, wait: Duration) {
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(wait, move || alive(&weak, |i| i.on_idle()));
        self.s.borrow_mut().idle_timer = Some(id);
    }

    fn on_idle(self: &Rc<Self>) {
        self.s.borrow_mut().idle_timer = None;
        if self.auto_hide() != AutoHide::Hide {
            self.schedule_idle();
            return;
        }
        self.hide_controls();
        self.hide_cursor();
    }
}
