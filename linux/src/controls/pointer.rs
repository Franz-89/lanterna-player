//! The pointer over the bar: hover, press, drag, release and the seek while dragging.

use crate::app::state::Drag;
use crate::app::state::Inner;
use crate::app::state::alive;
use crate::controls::layout;
use crate::controls::layout::WidgetId;
use crate::draw::anim::Target;
use crate::{i18n, theme};
use adw::prelude::*;
use gtk::glib;
use lanterna_core::controls::VolumeTrack;
use std::rc::Rc;
use std::time::{Duration, Instant};

impl Inner {
    // ------------------------------------------------------------------ pointer

    /// Window coordinates to bar coordinates.
    pub(crate) fn to_bar(&self, x: f32, y: f32) -> (f32, f32) {
        let bar = self.bar_rect();
        (x - bar.x, y - bar.y)
    }

    pub(crate) fn hit(&self, x: f32, y: f32) -> Option<WidgetId> {
        let (bx, by) = self.to_bar(x, y);
        // The skip and next-episode buttons stay while the bar is hidden.
        if let Some(id) = self.layer.read(|m| m.bar.prompt_hit(bx, by)) {
            return Some(id);
        }
        if !self.s.borrow().controls_visible {
            return None;
        }
        self.layer.read(|m| m.bar.hit(bx, by))
    }

    pub(crate) fn set_hot(self: &Rc<Self>, hot: Option<WidgetId>) {
        let old = std::mem::replace(&mut self.s.borrow_mut().hot, hot);
        if old == hot {
            return;
        }
        if let Some(id) = old {
            self.animate(Target::Hover(id), 0.0, theme::HOVER_ANIM);
        }
        if let Some(id) = hot {
            self.animate(Target::Hover(id), 1.0, theme::HOVER_ANIM);
        }
        self.sync_volume_expand();
        self.update_tooltip();
    }

    pub(crate) fn on_motion(self: &Rc<Self>, x: f32, y: f32) {
        let moved = {
            let mut s = self.s.borrow_mut();
            let moved = s.mouse != Some((x, y));
            s.mouse = Some((x, y));
            moved
        };
        if !moved {
            return;
        }
        self.activity();
        // Over the open panel nothing of the bar is hot.
        let on_panel = self.panel_hover(x, y);
        self.transcript_hover((!on_panel).then_some((x, y)));
        let hot = if on_panel { None } else { self.hit(x, y) };
        self.set_hot(hot);
        self.set_orient_hot(!on_panel && self.orient_hit(x, y));
        self.update_tooltip();
    }

    pub(crate) fn on_leave(self: &Rc<Self>) {
        self.s.borrow_mut().mouse = None;
        self.set_orient_hot(false);
        self.panel_hover_clear();
        self.transcript_hover(None);
        if self.s.borrow().pressed.is_none() {
            self.set_hot(None);
        }
        self.sync_volume_expand();
        self.update_tooltip();
        self.schedule_idle();
    }

    pub(crate) fn on_press(self: &Rc<Self>, gesture: &gtk::GestureDrag, x: f32, y: f32) {
        if self.panel_press(gesture, x, y) || self.transcript_press(gesture, x, y) {
            self.activity();
            return;
        }
        // Judged as the bar was before this press brought it back: a press on a bar that is hidden
        // or still fading in acts on the video, not on an invisible control.
        let (bx, by) = self.to_bar(x, y);
        let (id, in_bar) = {
            let s = self.s.borrow();
            let solid = s.wanted && s.controls_visible && self.layer.read(|m| m.controls_t >= 0.5);
            let bar = self.bar_rect();
            (
                self.layer.read(|m| m.bar.prompt_hit(bx, by)).or(if solid {
                    self.layer.read(|m| m.bar.hit(bx, by))
                } else {
                    None
                }),
                solid && bar.contains(x, y),
            )
        };
        self.activity();
        self.focus_clear();
        let on_header = self.on_header(f64::from(x), f64::from(y));
        {
            let mut s = self.s.borrow_mut();
            s.window_dragged = false;
            // From the video itself, never from a control or the header (which moves the window on its
            // own) and never in full screen.
            // A 360 video looks around instead, in full screen too.
            let can_drag = !self.window.is_fullscreen() || s.projection.is_360();
            let from_video = s.wanted && id.is_none() && !in_bar && !on_header && can_drag;
            s.window_drag_from = from_video.then_some((x, y));
        }
        // A 3D model: the drag turns it (with Shift it moves it) and never moves the window.
        if id.is_none() && !in_bar && !on_header {
            let shift = gesture
                .current_event_state()
                .contains(gtk::gdk::ModifierType::SHIFT_MASK);
            if self.begin_model_drag((x, y), false, false, shift) {
                self.s.borrow_mut().window_drag_from = None;
                return;
            }
        }
        if id.is_none() && !in_bar && !on_header && self.orient_hit(x, y) {
            // The orientation sphere: a click there resets the view; it never starts a drag.
            {
                let mut s = self.s.borrow_mut();
                s.window_drag_from = None;
                s.orient_pressed = true;
            }
            gesture.set_state(gtk::EventSequenceState::Claimed);
            self.cancel_click();
            return;
        }
        let Some(id) = id else {
            if in_bar {
                // Padding or a disabled control: the press stays on the bar (no pause, no full screen).
                gesture.set_state(gtk::EventSequenceState::Claimed);
                self.cancel_click();
            }
            return;
        };
        gesture.set_state(gtk::EventSequenceState::Claimed);
        self.cancel_click();
        self.layer.with(|m| {
            if let Some(w) = m.bar.widget_mut(id) {
                w.pressed = true;
            }
        });
        // The receiver sets the volume: the press says so and starts no drag.
        let locked = id == WidgetId::Volume && self.passthrough_volume_notice();
        {
            let mut s = self.s.borrow_mut();
            s.pressed = Some(id);
            s.drag = match id {
                WidgetId::Seek => Drag::Seek,
                WidgetId::Volume if locked => Drag::None,
                WidgetId::Volume => Drag::Volume,
                _ => Drag::None,
            };
        }
        if id == WidgetId::Seek {
            self.volume_expand_reset();
        }
        self.drag_to(x, false);
        self.sync_volume_expand();
        self.update_tooltip();
        self.layer.queue_draw();
    }

    pub(crate) fn on_drag(self: &Rc<Self>, gesture: &gtk::GestureDrag, x: f32, y: f32) {
        self.s.borrow_mut().mouse = Some((x, y));
        self.activity();
        if self.edit_drag(x, y) {
            return;
        }
        if self.s.borrow().look.is_some() {
            self.look_move(x, y);
            return;
        }
        if self.s.borrow().image_pan.is_some() {
            self.image_pan_move(x, y);
            return;
        }
        if self.s.borrow().model_drag.is_some() {
            self.model_drag_move(x, y);
            return;
        }
        self.maybe_move_window(gesture, x, y);
        let (pressed, drag) = {
            let s = self.s.borrow();
            (s.pressed, s.drag)
        };
        if drag != Drag::None {
            self.drag_to(x, true);
            self.update_tooltip();
        } else if let Some(id) = pressed {
            // A button shows as pressed only while the pointer is still over it.
            let over = self.hit(x, y) == Some(id);
            self.layer.with(|m| {
                if let Some(w) = m.bar.widget_mut(id) {
                    w.pressed = over;
                }
            });
            self.layer.queue_draw();
        }
    }

    /// The gesture was cancelled: forget the press, the drag and the scrub position.
    pub(crate) fn reset_press(self: &Rc<Self>) {
        self.panel_cancel();
        self.transcript_cancel();
        self.end_look(false);
        self.end_image_pan();
        self.end_model_drag();
        {
            let mut s = self.s.borrow_mut();
            s.window_drag_from = None;
            s.orient_pressed = false;
        }
        let casting = self.cast_active();
        let pressed = {
            let mut s = self.s.borrow_mut();
            // A cancelled seek drag leaves the player at a keyframe: finish it at the last position.
            if s.drag == Drag::Seek
                && !casting
                && let Some(t) = s.scrub
            {
                s.seek_shown = Some((t, Instant::now()));
                self.controller.seek_exact(t);
            }
            s.drag = Drag::None;
            s.scrub = None;
            s.scrub_throttle.reset();
            if let Some(timer) = s.scrub_timer.take() {
                timer.remove();
            }
            s.pressed.take()
        };
        if let Some(id) = pressed {
            self.layer.with(|m| {
                if let Some(w) = m.bar.widget_mut(id) {
                    w.pressed = false;
                }
            });
        }
        self.sync_bar();
        self.sync_volume_expand();
        self.schedule_idle();
        self.layer.queue_draw();
    }

    pub(crate) fn on_release(self: &Rc<Self>, x: f32, y: f32) {
        self.s.borrow_mut().window_drag_from = None;
        if self.panel_release(x, y) || self.transcript_release(x, y) {
            self.activity();
            return;
        }
        if std::mem::take(&mut self.s.borrow_mut().orient_pressed) {
            if self.orient_hit(x, y) {
                self.reset_view();
            }
            self.activity();
            return;
        }
        if self.end_look(true) {
            self.activity();
            return;
        }
        if self.end_image_pan() {
            self.activity();
            return;
        }
        if self.end_model_drag() {
            self.activity();
            return;
        }
        let (pressed, drag) = {
            let s = self.s.borrow();
            (s.pressed, s.drag)
        };
        let Some(id) = pressed else { return };
        if drag != Drag::None {
            self.drag_to(x, true);
        }
        let activate = drag == Drag::None && self.hit(x, y) == Some(id);
        self.layer.with(|m| {
            if let Some(w) = m.bar.widget_mut(id) {
                w.pressed = false;
            }
        });
        let casting = self.cast_active();
        let cast_seek = {
            let mut s = self.s.borrow_mut();
            s.pressed = None;
            s.drag = Drag::None;
            let scrub = s.scrub.take();
            if let Some(t) = scrub.filter(|_| !casting) {
                s.seek_shown = Some((t, Instant::now()));
                // The drag only asked for keyframes: the final position is the exact one.
                if drag == Drag::Seek {
                    self.controller.seek_exact(t);
                }
            }
            s.scrub_throttle.reset();
            if let Some(timer) = s.scrub_timer.take() {
                timer.remove();
            }
            scrub.filter(|_| casting && drag == Drag::Seek)
        };
        if let Some(t) = cast_seek {
            self.cast_seek_to(t);
        }
        if drag == Drag::Seek {
            let weak = Rc::downgrade(self);
            glib::timeout_add_local_once(
                theme::SEEK_SETTLE + Duration::from_millis(50),
                move || alive(&weak, |i| i.sync_bar()),
            );
        }
        self.activity();
        if activate {
            self.activate(id);
        }
        self.sync_bar();
        let hot = self.hit(x, y);
        self.set_hot(hot);
        self.sync_volume_expand();
        self.layer.queue_draw();
    }

    /// Moves the dragged slider to the pointer. `dragging` is false for the press itself: the knob
    /// only snaps to 100 % while it is being dragged.
    fn drag_to(self: &Rc<Self>, x: f32, dragging: bool) {
        let drag = self.s.borrow().drag;
        let id = match drag {
            Drag::Seek => WidgetId::Seek,
            Drag::Volume => WidgetId::Volume,
            Drag::None => return,
        };
        let (bx, _) = self.to_bar(x, 0.0);
        let Some(rect) = self.layer.read(|m| m.bar.widget(id).map(|w| w.rect)) else {
            return;
        };
        let frac = f64::from(layout::fraction_at(rect, bx));
        match drag {
            Drag::Seek => {
                let duration = self.view_duration();
                if duration <= 0.0 {
                    return;
                }
                let t = frac * duration;
                self.s.borrow_mut().scrub = Some(t);
                // The TV jumps once, when the knob is released.
                if !self.cast_active() {
                    self.scrub_seek(t);
                }
            }
            Drag::Volume if self.cast_active() => {
                let v = VolumeTrack::new(rect.w, true).volume(frac as f32, dragging);
                self.cast_set_volume(v);
            }
            Drag::Volume => {
                // Two parts: normal volume, then the boost to 130 % after the gap at 100 %.
                let v = VolumeTrack::new(rect.w, false).volume(frac as f32, dragging);
                self.controller.set_volume(v);
                // Dragging the slider unmutes, like the keys and the wheel (all three apps).
                if v > 0.0 && self.controller.state().muted {
                    self.controller.set_muted(false);
                }
                self.osd(move || i18n::volume(v), theme::OSD_HOLD);
            }
            Drag::None => {}
        }
        self.sync_bar();
    }

    /// A keyframe seek while dragging, at most one per `SCRUB_INTERVAL`; the newest target that
    /// was held back goes out when the interval ends.
    fn scrub_seek(self: &Rc<Self>, t: f64) {
        let now = Instant::now();
        let (allowed, wait, pending) = {
            let mut s = self.s.borrow_mut();
            let allowed = s.scrub_throttle.allow(now);
            (
                allowed,
                s.scrub_throttle.remaining(now),
                s.scrub_timer.is_some(),
            )
        };
        if allowed {
            self.controller.seek_scrub(t);
        } else if !pending {
            let weak = Rc::downgrade(self);
            let id = glib::timeout_add_local_once(wait, move || {
                alive(&weak, |i| {
                    let target = {
                        let mut s = i.s.borrow_mut();
                        s.scrub_timer = None;
                        if s.drag == Drag::Seek { s.scrub } else { None }
                    };
                    if let Some(t) = target {
                        i.s.borrow_mut().scrub_throttle.allow(Instant::now());
                        i.controller.seek_scrub(t);
                    }
                })
            });
            self.s.borrow_mut().scrub_timer = Some(id);
        }
    }
}
