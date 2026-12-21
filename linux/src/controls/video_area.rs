//! Clicks and drags on the video: the header bar, moving the window, pause and full screen.

use crate::app::state::Inner;
use crate::app::state::alive;
use adw::prelude::*;
use gtk::{gdk, glib};
use std::rc::Rc;
use std::time::Duration;

impl Inner {
    // ------------------------------------------------------------------ the video

    /// The point (overlay coordinates) is on the header bar.
    pub(crate) fn on_header(&self, x: f64, y: f64) -> bool {
        self.overlay
            .pick(x, y, gtk::PickFlags::DEFAULT)
            .is_some_and(|w| {
                w == *self.header.upcast_ref::<gtk::Widget>() || w.is_ancestor(&self.header)
            })
    }

    /// A press on the video that moved past the drag threshold hands the window to the compositor
    /// to move; the press is then not a click.
    pub(crate) fn maybe_move_window(self: &Rc<Self>, gesture: &gtk::GestureDrag, x: f32, y: f32) {
        let Some((fx, fy)) = self.s.borrow().window_drag_from else {
            return;
        };
        let threshold = gtk::Settings::default()
            .map_or(8, |s| s.gtk_dnd_drag_threshold())
            .max(1) as f32;
        if (x - fx).hypot(y - fy) < threshold {
            return;
        }
        {
            let mut s = self.s.borrow_mut();
            s.window_drag_from = None;
            s.window_dragged = true;
        }
        self.cancel_click();
        if self.drag_looks_around() {
            // 360 video: the drag turns the view, starting from the point of the press.
            self.begin_look((fx, fy));
            self.look_move(x, y);
            return;
        }
        if self.drag_pans_image() {
            // An enlarged picture: the drag moves the picture, from the point of the press.
            self.begin_image_pan((fx, fy));
            self.image_pan_move(x, y);
            return;
        }
        if self.window.is_fullscreen() {
            return;
        }
        let Some(toplevel) = self
            .window
            .surface()
            .and_then(|s| s.downcast::<gdk::Toplevel>().ok())
        else {
            return;
        };
        let Some(device) = gesture.device() else {
            return;
        };
        let time = gesture
            .last_event(gesture.current_sequence().as_ref())
            .map_or(gdk::CURRENT_TIME, |e| e.time());
        let at = gtk::graphene::Point::new(fx, fy);
        let at = self.overlay.compute_point(&self.window, &at).unwrap_or(at);
        let (sx, sy) = (f64::from(at.x()), f64::from(at.y()));
        toplevel.begin_move(&device, gdk::BUTTON_PRIMARY as i32, sx, sy, time);
    }

    pub(crate) fn cancel_click(&self) {
        if let Some(id) = self.s.borrow_mut().click_timer.take() {
            id.remove();
        }
    }

    /// First click of a possible double click on the video: pause once the double-click time passed.
    pub(crate) fn on_video_click(self: &Rc<Self>, presses: i32, x: f64, y: f64) {
        if presses != 1
            || !self.s.borrow().wanted
            || !self.s.borrow().profile.click_to_pause
            || self.s.borrow().window_dragged
        {
            return;
        }
        if self.on_header(x, y) {
            return;
        }
        self.cancel_click();
        let delay =
            gtk::Settings::default().map_or(400, |s| s.gtk_double_click_time().max(0) as u64);
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_millis(delay + 30), move || {
            alive(&weak, |i| {
                i.s.borrow_mut().click_timer = None;
                i.toggle_pause_or_cast();
            })
        });
        self.s.borrow_mut().click_timer = Some(id);
    }
}
