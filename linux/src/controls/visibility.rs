//! Showing and hiding the controls and the cursor, after two idle seconds of playback.

use crate::app::state::Drag;
use crate::app::state::Inner;
use crate::app::state::alive;
use crate::controls::layout;
use crate::draw::anim::Target;
use crate::theme;
use adw::prelude::*;
use gtk::{gdk, glib};
use std::rc::Rc;
use std::time::{Duration, Instant};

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

    fn can_auto_hide(&self) -> bool {
        let st = self.controller.state();
        let s = self.s.borrow();
        s.controls_visible
            && s.wanted
            && s.profile.auto_hide
            && !(s.profile.play_pause && st.paused)
            && !st.eof_reached
            && !s.popover_open
            && !s.panel_open
            && s.full_question.is_none()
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
        let wait = if self.can_auto_hide() {
            let idle = self.s.borrow().last_activity.elapsed();
            Some(
                theme::HIDE_AFTER
                    .saturating_sub(idle)
                    .max(Duration::from_millis(30)),
            )
        } else {
            None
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
        if !self.can_auto_hide() {
            return;
        }
        let (busy, idle) = {
            let s = self.s.borrow();
            (
                s.drag != Drag::None
                    || s.pressed.is_some()
                    || s.image_pan.is_some()
                    || s.model_drag.is_some(),
                s.last_activity.elapsed(),
            )
        };
        let busy = busy || self.pointer_on_controls() || self.volume_expanded();
        if busy || idle < theme::HIDE_AFTER {
            // A pointer resting on the controls keeps them; check again later.
            let wait = if busy {
                Duration::from_millis(500)
            } else {
                theme::HIDE_AFTER
                    .saturating_sub(idle)
                    .max(Duration::from_millis(30))
            };
            self.arm_idle(wait);
            return;
        }
        self.hide_controls();
        self.hide_cursor();
    }
}
