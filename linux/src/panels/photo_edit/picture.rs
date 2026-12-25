//! The picture beside the panel: the room it has in the window, and where it lies for the crop frame.

use std::rc::Rc;
use std::time::Instant;

use adw::prelude::*;
use gtk::glib;
use lanterna_core::panels::photo_edit::{PICTURE_FOLLOW, PICTURE_FOLLOW_EVERY};

use super::geometry::picture_margin;
use crate::app::state::{Inner, alive};

impl Inner {
    /// Pixels of the picture surface per dip.
    pub(crate) fn edit_scale(&self) -> f64 {
        self.window.surface().map_or(1.0, |s| s.scale()).max(1.0)
    }

    /// The video fills the window, or what the editor leaves of it: the crop frame would lie under the panel
    /// otherwise.
    pub(crate) fn edit_place_picture(self: &Rc<Self>) {
        let wide = if self.editing() && !self.s.borrow().closing {
            picture_margin(self.layer.width() as f32)
        } else {
            0
        };
        let video = self.video.widget();
        if video.margin_end() != wide {
            video.set_margin_end(wide);
            self.edit_follow_picture();
        }
    }

    /// The window has another size or scale: the picture is placed again and read again.
    pub(crate) fn edit_geometry_changed(self: &Rc<Self>) {
        if self.editing() {
            let scale = self.edit_scale();
            self.with_edit(|edit| edit.scale = scale);
            self.edit_place_picture();
            self.edit_follow_picture();
            self.layer.queue_draw();
        }
    }

    /// The crop frame is on the picture, or the next click on it picks the gray point.
    fn edit_needs_picture(&self) -> bool {
        self.read_edit(|e| e.panel.needs_picture()).unwrap_or(false)
    }

    /// The picture moves on the surface: its place is read now, and again until the player has followed.
    pub(crate) fn edit_follow_picture(self: &Rc<Self>) {
        if !self.edit_needs_picture() {
            return;
        }
        let start_timer = {
            let mut edit = self.photo_edit.borrow_mut();
            let Some(editing) = edit.open.as_mut() else {
                return;
            };
            editing.follow_until = Instant::now() + PICTURE_FOLLOW;
            editing.follow_timer.is_none()
        };
        if start_timer {
            let weak = Rc::downgrade(self);
            let id = glib::timeout_add_local(PICTURE_FOLLOW_EVERY, move || {
                let mut go = glib::ControlFlow::Break;
                alive(&weak, |i| go = i.on_edit_follow_timer());
                go
            });
            match self.photo_edit.borrow_mut().open.as_mut() {
                Some(editing) => editing.follow_timer = Some(id),
                None => id.remove(),
            }
        }
        self.read_edit_picture();
    }

    fn on_edit_follow_timer(self: &Rc<Self>) -> glib::ControlFlow {
        let wanted = self.edit_needs_picture();
        if wanted {
            self.read_edit_picture();
        }
        let mut edit = self.photo_edit.borrow_mut();
        match edit.open.as_mut() {
            Some(editing) if wanted && Instant::now() < editing.follow_until => {
                glib::ControlFlow::Continue
            }
            Some(editing) => {
                // The source ends with this answer.
                editing.follow_timer = None;
                glib::ControlFlow::Break
            }
            None => glib::ControlFlow::Break,
        }
    }

    /// Reads where the picture lies, while the editor has something on it. The place is one short lock of the
    /// player, so it is read here and not on the player's queue.
    fn read_edit_picture(self: &Rc<Self>) {
        let Some(player) = self.controller.player() else {
            return;
        };
        let scale = self.edit_scale();
        let followed = self.with_flow(|flow, panel| {
            flow.follow_picture(panel, scale, || player.edit_picture_rect())
        });
        if followed == Some(true) {
            self.with_edit(|edit| edit.scale = scale);
            self.sync_crop_frame();
            self.sync_edit_cursor();
        }
    }
}
