//! The application side of 3D models: the drags, the wheel, the pinch, the keys and the commands
//! of the bar and the menu. Everything here forwards a gesture to the core's `Player::model_*`
//! calls (each of which asks for a redraw by itself) and shows the switches the bar reflects.

use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::Player;
use lanterna_core::model3d::{ModelLayer, ModelLayers};

use super::{DragKind, ModelDrag, drag_for_press, seconds, wheel_zoom_steps, zoom_point};
use crate::app::state::{Inner, alive};
use crate::i18n;
use crate::input::KeyScope;

impl Inner {
    /// Reports a failed 3D model renderer as any file that cannot be opened.
    pub(crate) fn install_model_mode(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.video.set_model_error_handler(move |_| {
            // After the render that failed, not inside it.
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                alive(&weak, |i| i.osd_error(|| i18n::error_open().to_owned()));
            });
        });
    }

    /// A 3D model is the open file.
    pub(crate) fn model_open(&self) -> bool {
        let s = self.s.borrow();
        s.wanted && s.profile.keys == KeyScope::Model
    }

    /// The player, when a 3D model is the open file.
    fn model_player(&self) -> Option<Arc<Player>> {
        if self.model_open() {
            self.controller.player()
        } else {
            None
        }
    }

    /// The size of the view in the units of the pointer.
    fn model_viewport(&self) -> (f64, f64) {
        (
            f64::from(self.overlay.width().max(1)),
            f64::from(self.overlay.height().max(1)),
        )
    }

    // ------------------------------------------------------------------ the drags

    /// The press at `from` (overlay coordinates) starts a drag of the open model: the left button
    /// turns it, the middle one (or Shift and the left) moves it. False when the press is not on
    /// the model; the caller has said whether it is on a control, the bar or the header.
    pub(crate) fn begin_model_drag(
        self: &Rc<Self>,
        from: (f32, f32),
        on_chrome: bool,
        middle: bool,
        shift: bool,
    ) -> bool {
        let Some(kind) = drag_for_press(self.model_open(), on_chrome, middle, shift) else {
            return false;
        };
        let Some(player) = self.model_player() else {
            return false;
        };
        if self.s.borrow().model_drag.is_some() {
            return false;
        }
        self.s.borrow_mut().model_drag = Some(ModelDrag { kind, last: from });
        // The core stops the turntable while the model is held.
        player.model_begin_drag();
        self.overlay.set_cursor_from_name(Some("grabbing"));
        self.sync_bar();
        true
    }

    /// The middle button went down at (`x`, `y`): it moves the model, unless the point is on the
    /// header, the bar or a control.
    pub(crate) fn on_model_middle_press(self: &Rc<Self>, x: f32, y: f32) {
        let on_chrome = self.on_header(f64::from(x), f64::from(y))
            || self.hit(x, y).is_some()
            || (self.s.borrow().controls_visible && self.bar_rect().contains(x, y));
        self.activity();
        self.begin_model_drag((x, y), on_chrome, true, false);
    }

    /// The pointer moved during the drag.
    pub(crate) fn model_drag_move(&self, x: f32, y: f32) {
        let (kind, dx, dy) = {
            let mut s = self.s.borrow_mut();
            let Some(drag) = s.model_drag.as_mut() else {
                return;
            };
            let moved = (f64::from(x - drag.last.0), f64::from(y - drag.last.1));
            drag.last = (x, y);
            (drag.kind, moved.0, moved.1)
        };
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let Some(player) = self.controller.player() else {
            return;
        };
        let viewport = self.model_viewport();
        match kind {
            DragKind::Orbit => player.model_orbit(dx, dy, viewport, seconds()),
            DragKind::Pan => player.model_pan(dx, dy, viewport),
        }
    }

    /// Ends the drag; an orbit goes on turning a little (inertia). True when one was running.
    pub(crate) fn end_model_drag(&self) -> bool {
        if self.s.borrow_mut().model_drag.take().is_none() {
            return false;
        }
        if let Some(player) = self.controller.player() {
            player.model_release(seconds());
        }
        if self.s.borrow().cursor_hidden {
            self.overlay.set_cursor_from_name(Some("none"));
        } else {
            self.overlay.set_cursor(None::<&gdk::Cursor>);
        }
        true
    }

    // ------------------------------------------------------------------ the zoom

    /// The wheel: `delta` notches (positive: down) zoom towards the pointer, in fractions of a
    /// notch too.
    pub(crate) fn model_zoom_wheel(&self, delta: f64) {
        self.model_zoom_by_steps(wheel_zoom_steps(delta), true);
    }

    /// Plus and Minus: `steps` notches towards the centre of the view.
    pub(crate) fn model_zoom_key(&self, steps: i32) {
        self.model_zoom_by_steps(f64::from(steps), false);
    }

    fn model_zoom_by_steps(&self, steps: f64, at_pointer: bool) {
        let Some(player) = self.model_player() else {
            return;
        };
        if steps == 0.0 {
            return;
        }
        let viewport = self.model_viewport();
        let pointer = self.model_zoom_point(viewport, at_pointer);
        player.model_zoom_steps(steps, pointer, viewport);
    }

    /// A pinch of the touchpad: `factor` more (above 1) or less, towards the pointer.
    pub(crate) fn model_zoom_pinch(&self, factor: f64) {
        let Some(player) = self.model_player() else {
            return;
        };
        let viewport = self.model_viewport();
        let pointer = self.model_zoom_point(viewport, true);
        player.model_zoom_factor(factor, pointer, viewport);
    }

    fn model_zoom_point(&self, viewport: (f64, f64), at_pointer: bool) -> (f64, f64) {
        let mouse = if at_pointer {
            self.s.borrow().mouse
        } else {
            None
        };
        zoom_point(mouse, viewport)
    }

    // ------------------------------------------------------------------ the commands

    /// Ctrl and the arrows: `yaw` and `pitch` steps of the key turn (right and up are positive).
    pub(crate) fn model_look_step(self: &Rc<Self>, yaw: i32, pitch: i32) {
        if let Some(player) = self.model_player() {
            player.model_key_orbit(f64::from(yaw), f64::from(pitch));
            // The turn stops the turntable: the bar shows it.
            self.sync_bar();
        }
    }

    /// The camera goes back to the fitted view.
    pub(crate) fn model_reset_view(self: &Rc<Self>) {
        if let Some(player) = self.model_player() {
            player.model_reset();
            self.sync_bar();
        }
    }

    /// The turntable on or off.
    pub(crate) fn model_toggle_auto_rotate(self: &Rc<Self>) {
        let Some(player) = self.model_player() else {
            return;
        };
        if let Some(state) = player.model_state() {
            player.model_set_auto_rotate(!state.auto_rotate);
            self.sync_bar();
        }
    }

    /// The layers the open model has; none when no model is open.
    pub(crate) fn model_layers_available(&self) -> ModelLayers {
        self.model_player()
            .and_then(|player| player.model_state())
            .map_or(ModelLayers::NONE, |state| state.available)
    }

    /// A layer of the look (colour, relief, metal, glow, shadows) on or off; the core ignores one the
    /// file does not have. The bar, the menu and the open gear follow (`sync_bar`).
    pub(crate) fn model_toggle_layer(self: &Rc<Self>, layer: ModelLayer) {
        if let Some(player) = self.model_player() {
            player.model_toggle_layer(layer);
            self.sync_bar();
        }
    }

    /// The wireframe on or off.
    pub(crate) fn model_toggle_wireframe(self: &Rc<Self>) {
        let Some(player) = self.model_player() else {
            return;
        };
        if let Some(state) = player.model_state() {
            player.model_set_wireframe(!state.wireframe);
            self.sync_bar();
        }
    }
}
