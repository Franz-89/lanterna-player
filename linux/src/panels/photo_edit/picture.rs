//! The picture beside the panel: the room it has in the window, and where it lies for the crop frame.

use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;
use lanterna_core::panels::photo_edit::Tab;

use super::geometry::picture_margin;
use super::{EditNews, Session};
use crate::app::controller::Raw;
use crate::app::state::{Inner, alive};

/// How long after a change the place of the picture is read again, and how often: the player reports the size of its
/// surface, the zoom and the crop tool a few frames later.
const FOLLOW: Duration = Duration::from_millis(600);
const FOLLOW_EVERY: Duration = Duration::from_millis(30);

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
        self.read_edit(|e| e.panel.tab() == Tab::Crop || e.panel.picking_gray())
            .unwrap_or(false)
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
            editing.follow_until = Instant::now() + FOLLOW;
            editing.follow_timer.is_none()
        };
        if start_timer {
            let weak = Rc::downgrade(self);
            let id = glib::timeout_add_local(FOLLOW_EVERY, move || {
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

    /// Asks the player, on its own queue, where the picture lies.
    fn read_edit_picture(self: &Rc<Self>) {
        let session = {
            let mut edit = self.photo_edit.borrow_mut();
            let Some(editing) = edit.open.as_mut() else {
                return;
            };
            if std::mem::replace(&mut editing.picture_asked, true) {
                return;
            }
            editing.session
        };
        let bridge = self.controller.bridge();
        self.controller
            .on_player("read the place of the picture", move |p| {
                bridge.push(Raw::Edit(EditNews::Picture(session, p.edit_picture_rect())));
            });
    }

    pub(super) fn on_edit_picture(self: &Rc<Self>, session: Session, rect: Option<[f64; 4]>) {
        if !self.is_session(session) {
            return;
        }
        if let Some(editing) = self.photo_edit.borrow_mut().open.as_mut() {
            editing.picture_asked = false;
        }
        let scale = self.edit_scale();
        self.with_edit(|edit| {
            edit.scale = scale;
            edit.panel.set_picture(rect, scale);
        });
        self.sync_crop_frame();
        self.sync_edit_cursor();
    }
}
