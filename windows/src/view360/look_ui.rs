//! Interaction with 360 degree videos: drag to look around (with inertia), zoom, keyboard
//! rotation, the animated reset and the orient. Everything runs on the UI thread and talks to the
//! player directly through its cheap, non-blocking view setters.

use lanterna_core::{Player, ProjectionOverride};
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;

use crate::app::App;
use crate::controls::osd::Osd;

use crate::platform::util::Rect;
use crate::strings::Key;
use lanterna_core::video360::look as look360;

impl App {
    /// True when the current video is shown as a sphere.
    pub(crate) fn is_360(&self) -> bool {
        self.has_media && self.profile_now().view360 && self.projection.is_360()
    }

    /// The orient exists for 360 video outside Picture-in-Picture.
    fn orient_shown(&self) -> bool {
        self.is_360() && !self.win.is_pip()
    }

    /// A left-button drag on the video looks around instead of moving the window.
    pub(crate) fn drag_looks_around(&self) -> bool {
        self.orient_shown()
    }

    fn player(&self) -> Option<std::sync::Arc<Player>> {
        self.engine.player()
    }

    fn seconds(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64()
    }

    // ------------------------------------------------------------------ orient

    /// Pushes the current view to the orient. It only costs a redraw when the orient is
    /// on screen and the view really changed.
    pub(crate) fn sync_orient(&mut self) {
        let view = if self.orient_shown() {
            self.player().map(|p| p.view())
        } else {
            None
        };
        let visible =
            self.controls_visible || self.ui.as_ref().is_some_and(|u| u.controls_t() > 0.0);
        if self.ui.as_mut().is_some_and(|ui| ui.set_orient(view)) && visible {
            self.needs_commit = true;
        }
    }

    /// Whether the controls are showing and the pixel is on the orient.
    pub(crate) fn orient_hit(&self, x: i32, y: i32) -> bool {
        self.controls_visible
            && self.orient_shown()
            && self.ui.as_ref().is_some_and(|u| u.over_orient(x, y))
    }

    pub(crate) fn set_orient_hot(&mut self, hot: bool) {
        if self.ui.as_mut().is_some_and(|ui| ui.set_orient_hot(hot)) {
            self.needs_commit = true;
        }
    }

    pub(crate) fn orient_rect_px(&self) -> Option<Rect> {
        self.ui.as_ref().map(|u| u.orient_rect_px())
    }

    /// Heading and field of view (degrees) for UI Automation, `None` without a orient.
    pub(crate) fn orient_state(&self) -> Option<(u32, u32)> {
        let v = self.ui.as_ref()?.orient_view()?;
        Some((look360::heading_degrees(v.yaw), look360::fov_degrees(v.fov)))
    }

    // ------------------------------------------------------------------ view changes

    fn view_changed(&mut self) {
        self.sync_orient();
    }

    /// Stops everything that moves the view by itself.
    pub(crate) fn cancel_view_motion(&mut self) {
        if let Some(p) = self.player() {
            p.look_cancel();
        }
    }

    /// A drag of the view runs.
    pub(crate) fn is_looking(&self) -> bool {
        self.player().is_some_and(|p| p.look_is_dragging())
    }

    /// The view moves by itself (a coast or the reset): the animation timer keeps running.
    pub(crate) fn look_moving(&self) -> bool {
        self.player().is_some_and(|p| p.look_is_moving())
    }

    fn rotate(&mut self, dyaw: f64, dpitch: f64) {
        if let Some(p) = self.player()
            && let Err(e) = p.rotate_view(dyaw, dpitch)
        {
            log::warn!("rotate view: {e}");
        }
        self.view_changed();
    }

    pub(crate) fn look_step(&mut self, yaw: i32, pitch: i32) {
        self.cancel_view_motion();
        self.rotate(
            f64::from(yaw) * look360::KEY_STEP_DEG,
            f64::from(pitch) * look360::KEY_STEP_DEG,
        );
    }

    /// Zooms by `steps` notches (positive: narrower field of view) and shows the new field.
    pub(crate) fn zoom_view(&mut self, steps: f64) {
        self.cancel_view_motion();
        let Some(p) = self.player() else { return };
        if let Err(e) = p.zoom_view(look360::ZOOM_STEP.powf(steps)) {
            log::warn!("zoom view: {e}");
        }
        let fov = p.view().fov;
        self.view_changed();
        self.osd(Osd::FieldOfView(look360::fov_degrees(fov)));
    }

    /// Back to the initial direction and field of view, animated by the core's clock.
    pub(crate) fn reset_view(&mut self) {
        if !self.is_360() {
            return;
        }
        self.cancel_view_motion();
        let now = self.seconds();
        if self.player().is_some_and(|p| p.look_reset(now)) {
            self.arm_anim_timer();
        }
    }

    /// Advances the coast or the reset to now. Called by the animation timer.
    pub(crate) fn tick_look(&mut self) {
        let Some(p) = self.player() else { return };
        if !p.look_is_moving() {
            return;
        }
        let more = p.look_tick(self.seconds());
        self.view_changed();
        if !more {
            self.log_frame_counters("look motion end");
        }
    }

    /// A 360 mode chosen from the menu (`None`: follow the file).
    pub(crate) fn set_projection_choice(&mut self, choice: Option<ProjectionOverride>) {
        if !self.profile.view360 {
            return;
        }
        self.proj_choice = choice;
        self.engine
            .run("360 mode", move |p| p.set_projection(choice));
    }

    /// The player reported a new projection for the current file.
    pub(crate) fn on_projection(&mut self, p: lanterna_core::Projection) {
        if !self.profile.view360 {
            return;
        }
        let was_360 = self.projection.is_360();
        self.projection = p;
        if p.is_360() {
            self.fill_screen = false;
        }
        self.end_look(false);
        self.end_image_pan();
        self.cancel_view_motion();
        self.sync_orient();
        self.sync_bar();
        if p.is_360() != was_360 {
            self.osd(if p.is_360() {
                Key::Osd360On
            } else {
                Key::Osd360Off
            });
        }
    }

    // ------------------------------------------------------------------ drag

    /// The press on the video moved past the drag threshold: start looking around from the press point.
    pub(crate) fn begin_look(&mut self, from: (i32, i32)) {
        let Some(p) = self.player() else { return };
        p.look_begin((f64::from(from.0), f64::from(from.1)));
        crate::window::wndproc::set_look_cursor(true);
        self.log_frame_counters("drag start");
    }

    /// The pointer moved during a drag.
    pub(crate) fn look_move(&mut self, x: i32, y: i32) {
        let (w, h) = self.client();
        let now = self.seconds();
        let Some(p) = self.player() else { return };
        if p.look_move(
            (f64::from(x), f64::from(y)),
            now,
            (f64::from(w), f64::from(h)),
        ) {
            self.view_changed();
        }
    }

    /// Ends a drag. With `coast` the release speed becomes inertia. True when a drag was running.
    pub(crate) fn end_look(&mut self, coast: bool) -> bool {
        let now = self.seconds();
        let Some(p) = self.player() else {
            return false;
        };
        if !p.look_end(now, coast) {
            return false;
        }
        crate::window::wndproc::set_look_cursor(false);
        // SAFETY: releasing our own capture (a no-op when it is already gone).
        unsafe {
            let _ = ReleaseCapture();
        }
        if p.look_is_moving() {
            self.arm_anim_timer();
        } else {
            self.log_frame_counters("drag end");
        }
        true
    }

    /// Debug aid for the smoothness check: with `--verbose` writes mpv's dropped and delayed frame
    /// counters to the log.
    fn log_frame_counters(&self, when: &'static str) {
        if !log::log_enabled!(log::Level::Debug) {
            return;
        }
        self.engine.run("frame counters", move |p| {
            let get = |name: &str| p.mpv_property(name).unwrap_or_else(|_| "?".into());
            log::debug!(
                "frame counters ({when}): vo-dropped={} decoder-dropped={} delayed={}",
                get("frame-drop-count"),
                get("decoder-frame-drop-count"),
                get("vo-delayed-frame-count"),
            );
            Ok(())
        });
    }
}
