//! The application side of pictures: zoom, the drag that moves an enlarged picture, rotation and
//! the slideshow. Everything here forwards a gesture to the core and shows its answer; the rules
//! of zoom, fit and timing are the core's. Mirrors `windows/src/image_mode/view.rs`.

use std::rc::Rc;

use adw::prelude::*;
use gtk::gdk;
use lanterna_core::ImageViewState;
use lanterna_core::image::{self, ActualSizeStep};
use lanterna_core::media::profile::BarSet;

use crate::app::state::Inner;
use crate::audio_mode;
use crate::i18n::{self, Key};
use crate::theme;

impl Inner {
    /// The bar follows the open file (or the empty window): a file that is not offered Picture-in-Picture
    /// ends it, and a drag of the picture ends. The only place that reacts to the kind of the file
    /// changing the bar.
    pub(crate) fn sync_bar_set(self: &Rc<Self>) {
        self.end_image_pan();
        self.end_model_drag();
        if !self.profile().pip && crate::pip::is_pip() {
            self.leave_pip();
        }
        let set = self.bar_set();
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        let changed = self.layer.with(|m| {
            let changed = m.bar.set_bar(set);
            m.sync_geometry(w, h);
            changed
        });
        if changed {
            self.layer.queue_draw();
        }
    }

    /// The set of controls the bar shows: the one the file's profile asks for, except that the
    /// compact bar needs the compact window (full screen and a maximized window have the normal bar).
    pub(crate) fn bar_set(&self) -> BarSet {
        self.profile()
            .bar
            .shown(audio_mode::audio_compact(&self.window))
    }

    /// A picture is open and no 360 view is on: zoom and pan apply.
    pub(crate) fn can_image_zoom_pan(&self) -> bool {
        let s = self.s.borrow();
        s.wanted && s.profile.zoom_pan && !(s.projection.is_360() && s.profile.view360)
    }

    /// The zoom and pan of the open flat picture, or `None` when it is not one.
    pub(crate) fn image_view_state(&self) -> Option<ImageViewState> {
        if !self.can_image_zoom_pan() {
            return None;
        }
        self.controller.player()?.image_view()
    }

    /// A drag on the video moves the picture instead of the window.
    pub(crate) fn drag_pans_image(&self) -> bool {
        !crate::pip::is_pip() && self.image_view_state().is_some_and(|v| v.pannable)
    }

    /// Pixels of the video surface per logical pixel of the window.
    fn surface_scale(&self) -> f64 {
        self.window
            .surface()
            .map_or(1.0, |s| s.scale())
            .max(f64::MIN_POSITIVE)
    }

    /// A point of the window as the pixel of the video surface the core expects: physical pixels
    /// from its top-left corner.
    pub(crate) fn image_point(&self, at: (f32, f32)) -> (f64, f64) {
        let scale = self.surface_scale();
        (f64::from(at.0) * scale, f64::from(at.1) * scale)
    }

    fn show_image_zoom(self: &Rc<Self>, state: ImageViewState) {
        let percent = image::zoom_percent(state.fit, state.scale);
        self.osd(move || i18n::image_zoom(percent), theme::OSD_HOLD);
    }

    /// Zooms by `factor` around `cursor` (physical pixels of the video, or the centre).
    fn zoom_image(self: &Rc<Self>, factor: f64, cursor: Option<(f64, f64)>) {
        if !self.can_image_zoom_pan() {
            return;
        }
        let Some(player) = self.controller.player() else {
            return;
        };
        if let Err(e) = player.zoom_image(factor, cursor) {
            eprintln!("lanterna: zoom image: {e}");
            return;
        }
        if let Some(state) = player.image_view() {
            self.show_image_zoom(state);
        }
        self.edit_follow_picture();
        self.sync_bar();
    }

    /// Plus and Minus: `steps` quarter zooms around the centre.
    pub(crate) fn zoom_image_by_key(self: &Rc<Self>, steps: i32) {
        if steps != 0 {
            self.zoom_image(image::key_zoom_factor(steps), None);
        }
    }

    /// The wheel or a two-finger scroll: `notches` upwards (negative: downwards) around the
    /// pointer.
    pub(crate) fn zoom_image_by_wheel(self: &Rc<Self>, notches: f64) {
        if notches == 0.0 {
            return;
        }
        let at = self.s.borrow().mouse.map(|m| self.image_point(m));
        self.zoom_image(image::wheel_zoom_factor(notches), at);
    }

    /// A pinch around the pointer (or the centre when it is not on the picture).
    pub(crate) fn zoom_image_by_pinch(self: &Rc<Self>, factor: f64) {
        let at = self.s.borrow().mouse.map(|m| self.image_point(m));
        self.zoom_image(factor, at);
    }

    /// Fit or actual size, around the centre.
    pub(crate) fn toggle_image_actual_size(self: &Rc<Self>) {
        if !self.can_image_zoom_pan() {
            return;
        }
        let Some(player) = self.controller.player() else {
            return;
        };
        if let Err(e) = player.toggle_image_actual_size(None) {
            eprintln!("lanterna: actual size: {e}");
            return;
        }
        if let Some(state) = player.image_view() {
            self.show_image_zoom(state);
        }
        self.edit_follow_picture();
        self.sync_bar();
    }

    /// Actual size chosen from the menu: 1:1, whatever the zoom is now.
    pub(crate) fn set_image_actual_size(self: &Rc<Self>) {
        if !self.can_image_zoom_pan() {
            return;
        }
        let Some(player) = self.controller.player() else {
            return;
        };
        let Some(before) = player.image_view() else {
            return;
        };
        let done = match image::actual_size_step(before) {
            ActualSizeStep::Toggle => player.toggle_image_actual_size(None),
            ActualSizeStep::Zoom(factor) => player.zoom_image(factor, None),
            ActualSizeStep::Keep => Ok(()),
        };
        if let Err(e) = done {
            eprintln!("lanterna: actual size: {e}");
            return;
        }
        if let Some(state) = player.image_view() {
            self.show_image_zoom(state);
        }
        self.edit_follow_picture();
        self.sync_bar();
    }

    /// Back to Fit with the picture in the middle.
    pub(crate) fn reset_image_view(self: &Rc<Self>) {
        if !self.can_image_zoom_pan() {
            return;
        }
        let Some(player) = self.controller.player() else {
            return;
        };
        if let Err(e) = player.reset_image_view() {
            eprintln!("lanterna: reset image view: {e}");
            return;
        }
        if let Some(state) = player.image_view() {
            self.show_image_zoom(state);
        }
        self.edit_follow_picture();
        self.sync_bar();
    }

    /// R and Shift+R: `steps` quarter turns clockwise (negative: counterclockwise).
    pub(crate) fn rotate_image_step(self: &Rc<Self>, steps: i32) {
        let current = self
            .controller
            .file_preferences()
            .rotation
            .unwrap_or_default();
        self.rotate_video(image::rotation_after(current, steps));
    }

    /// Space and the bar's button: starts or stops the slideshow.
    pub(crate) fn toggle_slideshow(self: &Rc<Self>) {
        if !self.s.borrow().wanted || !self.profile().slideshow {
            return;
        }
        let on = !self.controller.state().slideshow;
        self.controller.set_slideshow(on);
    }

    /// The picture has a clip to play and is not shown as a sphere: the button, the menu entry and
    /// L are offered.
    pub(crate) fn motion_offered(&self) -> bool {
        let picture = {
            let s = self.s.borrow();
            s.wanted && s.profile.image_pipeline
        };
        picture && !self.editing() && !self.is_360() && self.controller.has_motion()
    }

    /// L and the bar's button: plays the clip of the photo, or brings the picture back, on the
    /// player's queue like every other command.
    pub(crate) fn toggle_motion(self: &Rc<Self>) {
        if !self.motion_offered() {
            return;
        }
        self.controller.toggle_motion();
    }

    /// The slideshow started or stopped by itself or by a command: say so.
    pub(crate) fn slideshow_changed(self: &Rc<Self>, running: bool) {
        self.osd_key(
            if running {
                Key::OsdSlideshowStarted
            } else {
                Key::OsdSlideshowStopped
            },
            theme::OSD_HOLD,
        );
    }

    // ------------------------------------------------------------------ pan drag

    /// The press on an enlarged picture moved past the drag threshold: the drag moves the picture.
    pub(crate) fn begin_image_pan(&self, from: (f32, f32)) {
        self.s.borrow_mut().image_pan = Some(from);
        self.overlay.set_cursor_from_name(Some("grabbing"));
    }

    /// The pointer moved during the drag.
    pub(crate) fn image_pan_move(self: &Rc<Self>, x: f32, y: f32) {
        let scale = self.surface_scale();
        let (dx, dy) = {
            let mut s = self.s.borrow_mut();
            let Some(last) = s.image_pan.as_mut() else {
                return;
            };
            let delta = (f64::from(x - last.0) * scale, f64::from(y - last.1) * scale);
            *last = (x, y);
            delta
        };
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        if let Some(player) = self.controller.player()
            && let Err(e) = player.pan_image(dx, dy)
        {
            eprintln!("lanterna: pan image: {e}");
        }
        self.edit_follow_picture();
    }

    /// Ends the drag. True when one was running.
    pub(crate) fn end_image_pan(&self) -> bool {
        if self.s.borrow_mut().image_pan.take().is_none() {
            return false;
        }
        if self.s.borrow().cursor_hidden {
            self.overlay.set_cursor_from_name(Some("none"));
        } else {
            self.overlay.set_cursor(None::<&gdk::Cursor>);
        }
        true
    }
}
