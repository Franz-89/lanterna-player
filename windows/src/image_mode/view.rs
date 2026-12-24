//! Image zoom, pan, wheel and slideshow interactions on [`App`].
//!
//! All zoom, fit, pan and slideshow rules live in `lanterna-core`; this module only forwards user
//! gestures, reads back [`ImageViewState`] for OSD/bar sync, and manages pointer drag capture.

use lanterna_core::ImageViewState;
use lanterna_core::image::{self, ActualSizeStep};
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;

use crate::app::App;
use crate::controls::osd::Osd;
use crate::platform::util::WHEEL_NOTCH;

/// Zoom factor for a raw Windows mouse wheel `delta` (120 units per notch), proportional for
/// high-resolution wheels and touchpads.
pub fn wheel_zoom_factor(delta: i32) -> f64 {
    image::wheel_zoom_factor(f64::from(delta) / f64::from(WHEEL_NOTCH))
}

impl App {
    /// True when flat-image zoom and pan apply (an image is open and no 360 view is active).
    pub(crate) fn can_image_zoom_pan(&self) -> bool {
        self.has_media && self.profile.zoom_pan && !self.is_360()
    }

    /// Snapshot of the loaded image's zoom/pan state, or `None` when not viewing a flat image.
    pub(crate) fn image_view_state(&self) -> Option<ImageViewState> {
        if !self.can_image_zoom_pan() {
            return None;
        }
        self.engine.player()?.image_view()
    }

    /// True when dragging the picture should pan it instead of moving the window.
    pub(crate) fn drag_pans_image(&self) -> bool {
        self.image_view_state().is_some_and(|v| v.pannable)
    }

    fn show_image_zoom_osd(&mut self, state: ImageViewState) {
        self.osd(Osd::ImageZoom(image::zoom_percent(state.fit, state.scale)));
    }

    /// Zooms the image by `factor` around `cursor` (container-relative physical pixels, or centre).
    pub(crate) fn zoom_image(&mut self, factor: f64, cursor: Option<(f64, f64)>) {
        if !self.can_image_zoom_pan() {
            return;
        }
        let Some(p) = self.engine.player() else {
            return;
        };
        if let Err(e) = p.zoom_image(factor, cursor) {
            log::warn!("zoom image: {e}");
            return;
        }
        if let Some(state) = p.image_view() {
            self.show_image_zoom_osd(state);
        }
        self.edit_follow_picture();
        self.sync_bar();
    }

    /// Keyboard zoom by `steps` (positive zooms in, negative zooms out) around the centre.
    pub(crate) fn zoom_image_by_key(&mut self, steps: i32) {
        if steps == 0 {
            return;
        }
        self.zoom_image(image::key_zoom_factor(steps), None);
    }

    /// Wheel zoom at client pixel `at` using raw `delta`.
    pub(crate) fn zoom_image_by_wheel(&mut self, delta: i32, at: (i32, i32)) {
        if delta == 0 {
            return;
        }
        self.zoom_image(
            wheel_zoom_factor(delta),
            Some((f64::from(at.0), f64::from(at.1))),
        );
    }

    /// Toggles between Fit and actual size around `cursor` (or centre).
    pub(crate) fn toggle_image_actual_size(&mut self, cursor: Option<(f64, f64)>) {
        if !self.can_image_zoom_pan() {
            return;
        }
        let Some(p) = self.engine.player() else {
            return;
        };
        if let Err(e) = p.toggle_image_actual_size(cursor) {
            log::warn!("toggle image actual size: {e}");
            return;
        }
        if let Some(state) = p.image_view() {
            self.show_image_zoom_osd(state);
        }
        self.edit_follow_picture();
        self.sync_bar();
    }

    /// Explicitly selects actual size (1:1, or core's toggle target from Fit) from the menu.
    pub(crate) fn set_image_actual_size(&mut self) {
        if !self.can_image_zoom_pan() {
            return;
        }
        let Some(p) = self.engine.player() else {
            return;
        };
        let Some(before) = p.image_view() else {
            return;
        };
        let res = match image::actual_size_step(before) {
            ActualSizeStep::Toggle => p.toggle_image_actual_size(None),
            ActualSizeStep::Zoom(factor) => p.zoom_image(factor, None),
            ActualSizeStep::Keep => Ok(()),
        };
        if let Err(e) = res {
            log::warn!("actual size: {e}");
            return;
        }
        if let Some(state) = p.image_view() {
            self.show_image_zoom_osd(state);
        }
        self.edit_follow_picture();
        self.sync_bar();
    }

    /// Resets the loaded image back to Fit with no pan.
    pub(crate) fn reset_image_view(&mut self) {
        if !self.can_image_zoom_pan() {
            return;
        }
        let Some(p) = self.engine.player() else {
            return;
        };
        if let Err(e) = p.reset_image_view() {
            log::warn!("reset image view: {e}");
            return;
        }
        if let Some(state) = p.image_view() {
            self.show_image_zoom_osd(state);
        }
        self.edit_follow_picture();
        self.sync_bar();
    }

    /// Rotates the current image by `steps` quarter turns clockwise (+1) or counterclockwise (-1).
    pub(crate) fn rotate_image_step(&mut self, steps: i32) {
        if !self.profile.rotate || self.is_360() || self.loading {
            return;
        }
        let current = self.file_prefs.rotation.unwrap_or_default();
        self.rotate_video(image::rotation_after(current, steps));
    }

    /// Starts or stops the slideshow through the engine worker.
    pub(crate) fn toggle_slideshow(&mut self) {
        if !self.has_media || !self.profile.slideshow {
            return;
        }
        let next = !self.st.slideshow;
        self.engine.run("slideshow", move |p| {
            let _ = p.set_slideshow(next)?;
            Ok(())
        });
    }

    /// The picture has a clip to play and nothing (the 360 view) keeps it from playing.
    pub(crate) fn motion_offered(&self) -> bool {
        self.has_media
            && !self.editing()
            && self.profile.image_pipeline
            && !self.is_360()
            && self
                .info
                .as_ref()
                .is_some_and(|i| i.image.as_ref().is_some_and(|d| d.motion))
    }

    /// Plays the motion of the photo, or brings the picture back, through the engine worker.
    pub(crate) fn toggle_motion(&mut self) {
        if !self.motion_offered() {
            return;
        }
        self.engine.run("motion", |p| {
            let _ = p.toggle_motion()?;
            Ok(())
        });
    }

    // ------------------------------------------------------------------ pan drag

    pub(crate) fn begin_image_pan(&mut self, from: (i32, i32)) {
        self.image_pan = Some(from);
        crate::window::wndproc::set_look_cursor(true);
    }

    pub(crate) fn image_pan_move(&mut self, x: i32, y: i32) {
        let Some(last) = self.image_pan.as_mut() else {
            return;
        };
        let (dx, dy) = (x - last.0, y - last.1);
        if dx == 0 && dy == 0 {
            return;
        }
        *last = (x, y);
        if let Some(p) = self.engine.player()
            && let Err(e) = p.pan_image(f64::from(dx), f64::from(dy))
        {
            log::warn!("pan image: {e}");
        }
        self.edit_follow_picture();
    }

    pub(crate) fn end_image_pan(&mut self) -> bool {
        if self.image_pan.take().is_none() {
            return false;
        }
        crate::window::wndproc::set_look_cursor(false);
        // SAFETY: releasing our own capture (a no-op when already gone).
        unsafe {
            let _ = ReleaseCapture();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_zoom_factor_is_1_2_per_notch_and_proportional_for_high_res() {
        assert!((wheel_zoom_factor(120) - 1.2).abs() < 1e-12);
        assert!((wheel_zoom_factor(-120) - (1.0 / 1.2)).abs() < 1e-12);
        assert!((wheel_zoom_factor(0) - 1.0).abs() < 1e-12);
        assert!((wheel_zoom_factor(60) - 1.2_f64.sqrt()).abs() < 1e-12);
        assert!((wheel_zoom_factor(-60) - (1.0 / 1.2_f64.sqrt())).abs() < 1e-12);
        // Four quarter-notches compose to one full notch.
        let quarter = wheel_zoom_factor(30);
        assert!((quarter.powi(4) - 1.2).abs() < 1e-12);
    }
}
