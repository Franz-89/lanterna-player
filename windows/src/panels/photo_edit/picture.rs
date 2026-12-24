//! The picture beside the panel: the room it has in the window, and where it lies for the crop frame.

use std::time::{Duration, Instant};

use lanterna_core::panels::photo_edit::Tab;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, MoveWindow, SetTimer};

use crate::app::{App, TIMER_EDIT_FOLLOW};
use crate::theme;

/// Least width of the picture beside the panel, in dip. In a narrower window the panel covers the picture.
const PICTURE_MIN_W: f32 = 240.0;
/// How long after a change the place of the picture is read again, and how often: the player reports the size of its
/// window, the zoom and the crop tool a few frames later.
const FOLLOW: Duration = Duration::from_millis(600);
const FOLLOW_EVERY_MS: u32 = 30;

/// Width in pixels of the picture in a window `window_w` pixels wide while the editor is open.
pub(super) fn picture_width(window_w: i32, scale: f32) -> i32 {
    // As far from the panel as the panel is from the window, so that the frame can be taken hold of there.
    let panel = (theme::SETTINGS_W + 2.0 * theme::SETTINGS_INSET) * scale;
    let left = window_w as f32 - panel;
    if left >= PICTURE_MIN_W * scale {
        left.round() as i32
    } else {
        window_w
    }
}

impl App {
    /// The window of the player fills the client area, or what the editor leaves of it: the crop frame would lie
    /// under the panel otherwise.
    pub(crate) fn place_container(&self) {
        if self.win.is_compact() {
            return;
        }
        let (w, h) = self.client();
        let w = if self.editing() {
            picture_width(w, self.scale)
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

    /// The crop frame is on the picture, or the next click on it picks the gray point.
    fn edit_needs_picture(&self) -> bool {
        self.edit_panel()
            .is_some_and(|panel| panel.tab() == Tab::Crop || panel.picking_gray())
    }

    /// The picture moves on the surface: its place is read now, and again until the player has followed.
    pub(crate) fn edit_follow_picture(&mut self) {
        let wanted = self.edit_needs_picture();
        if let Some(editing) = &mut self.photo_edit.open
            && wanted
        {
            editing.follow_until = Instant::now() + FOLLOW;
            if !editing.follow_timer {
                // SAFETY: plain timer call on our own window.
                editing.follow_timer = unsafe {
                    SetTimer(Some(self.hwnd), TIMER_EDIT_FOLLOW, FOLLOW_EVERY_MS, None) != 0
                };
            }
            self.read_edit_picture();
        }
    }

    pub fn on_edit_follow_timer(&mut self) {
        let wanted = self.edit_needs_picture();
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
        let rect = self.engine.player().and_then(|p| p.edit_picture_rect());
        let scale = f64::from(self.scale);
        if let Some(panel) = self.edit_panel_mut() {
            panel.set_picture(rect, scale);
            self.sync_crop_frame();
            self.sync_edit_cursor();
        }
    }
}
