//! The picture beside the panel: the room it has in the window, and where it lies for the crop frame.

use std::time::Instant;

use lanterna_core::panels::photo_edit::{
    EditPanel, PICTURE_FOLLOW, PICTURE_FOLLOW_EVERY, picture_width,
};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, MoveWindow, SetTimer};

use crate::app::{App, TIMER_EDIT_FOLLOW};

impl App {
    /// The window of the player fills the client area, or what the editor leaves of it: the crop frame would lie
    /// under the panel otherwise.
    pub(crate) fn place_container(&self) {
        if self.win.is_compact() {
            return;
        }
        let (w, h) = self.client();
        let w = if self.editing() {
            picture_width(w as f32, self.scale) as i32
        } else {
            w
        };
        // SAFETY: moving our own child window.
        unsafe {
            let _ = MoveWindow(self.container, 0, 0, w, h, true);
        }
    }

    /// The window has another size or scale: everything around the picture is painted again.
    pub(crate) fn edit_geometry_changed(&mut self) {
        if let Some(editing) = &mut self.photo_edit.open {
            editing.crop_shown = None;
            self.edit_follow_picture();
        }
    }

    /// The picture moves on the surface: its place is read now, and again until the player has followed.
    pub(crate) fn edit_follow_picture(&mut self) {
        let wanted = self.edit_panel().is_some_and(EditPanel::needs_picture);
        if let Some(editing) = &mut self.photo_edit.open
            && wanted
        {
            editing.follow_until = Instant::now() + PICTURE_FOLLOW;
            if !editing.follow_timer {
                // SAFETY: plain timer call on our own window.
                let every = PICTURE_FOLLOW_EVERY.as_millis() as u32;
                editing.follow_timer =
                    unsafe { SetTimer(Some(self.hwnd), TIMER_EDIT_FOLLOW, every, None) != 0 };
            }
            self.read_edit_picture();
        }
    }

    pub fn on_edit_follow_timer(&mut self) {
        let wanted = self.edit_panel().is_some_and(EditPanel::needs_picture);
        if wanted {
            self.read_edit_picture();
        }
        if let Some(editing) = &mut self.photo_edit.open
            && (!wanted || Instant::now() >= editing.follow_until)
        {
            editing.follow_timer = false;
            // SAFETY: plain timer call on our own window.
            let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_EDIT_FOLLOW) };
        }
        self.flush();
    }

    fn read_edit_picture(&mut self) {
        let scale = f64::from(self.scale);
        let player = self.engine.player();
        let followed = self.edit_parts().is_some_and(|(flow, panel)| {
            flow.follow_picture(panel, scale, || player?.edit_picture_rect())
        });
        if followed {
            self.sync_crop_frame();
            self.sync_edit_cursor();
        }
    }
}
