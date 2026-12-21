//! Interaction with 360 degree videos: drag to look around (with inertia), zoom, keyboard
//! rotation, the animated reset and the orient. Everything runs on the UI thread and talks to the
//! player directly through its cheap, non-blocking view setters.

use std::time::Instant;

use lanterna_core::{Player, ProjectionOverride, ViewState};
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;

use crate::app::{App, LookDrag};
use crate::controls::osd::Osd;

use crate::draw::anim::Target;
use crate::platform::util::Rect;
use crate::strings::Key;
use crate::theme;
use crate::view360::orient_sphere::OrientView;
use lanterna_core::video360::look::{self as look360, Inertia, Sample};

/// Samples older than this are dropped from a drag (only the last 100 ms matter for the release).
const SAMPLE_KEEP: f64 = 0.25;

impl App {
    /// True when the current video is shown as a sphere.
    pub(crate) fn is_360(&self) -> bool {
        self.has_media && self.profile.view360 && self.projection.is_360()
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
            self.player().map(|p| p.view()).map(|v| OrientView {
                yaw: v.yaw as f32,
                pitch: v.pitch as f32,
                roll: v.roll as f32,
                fov: v.fov as f32,
            })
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
        Some((
            look360::heading_degrees(f64::from(v.yaw)),
            look360::fov_degrees(f64::from(v.fov)),
        ))
    }

    // ------------------------------------------------------------------ view changes

    fn view_changed(&mut self) {
        self.sync_orient();
    }

    /// Stops everything that moves the view by itself.
    pub(crate) fn cancel_view_motion(&mut self) {
        self.inertia = None;
        if self.view_reset.take().is_some() {
            self.anim.cancel(Target::ViewReset);
        }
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

    /// Back to the initial direction and field of view, animated.
    pub(crate) fn reset_view(&mut self) {
        if !self.is_360() {
            return;
        }
        self.cancel_view_motion();
        let Some(p) = self.player() else { return };
        let (from, to) = (p.view(), ViewState::initial(&p.projection()));
        if from == to {
            return;
        }
        self.view_reset = Some((from, to));
        self.animate(Target::ViewReset, 1.0, theme::VIEW_RESET_ANIM);
    }

    /// One step of the reset animation; `t` is its eased progress.
    pub(crate) fn apply_view_reset(&mut self, t: f32) {
        let Some((from, to)) = self.view_reset else {
            return;
        };
        let Some(p) = self.player() else { return };
        if t >= 1.0 {
            self.view_reset = None;
            let _ = p.reset_view();
        } else {
            let v = look360::lerp_view(&from, &to, f64::from(t));
            let _ = p.set_view(v.yaw, v.pitch, v.fov);
        }
        self.view_changed();
    }

    /// Advances the inertia by the time since the last frame. Called by the animation timer.
    pub(crate) fn tick_inertia(&mut self) {
        let Some(mut v) = self.inertia else { return };
        let now = Instant::now();
        let dt = now.duration_since(self.inertia_t).as_secs_f64();
        self.inertia_t = now;
        let (dyaw, dpitch) = v.step(dt);
        self.rotate(dyaw, dpitch);
        self.inertia = v.is_moving().then_some(v);
        if self.inertia.is_none() {
            self.log_frame_counters("inertia end");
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
        self.cancel_view_motion();
        self.look = Some(LookDrag {
            last: from,
            samples: Vec::new(),
        });
        crate::window::wndproc::set_look_cursor(true);
        self.log_frame_counters("drag start");
    }

    /// The pointer moved during a drag.
    pub(crate) fn look_move(&mut self, x: i32, y: i32) {
        let (w, h) = self.client();
        let Some(fov) = self.player().map(|p| p.view().fov) else {
            return;
        };
        let now = self.seconds();
        let Some(l) = self.look.as_mut() else { return };
        let (dx, dy) = (x - l.last.0, y - l.last.1);
        if dx == 0 && dy == 0 {
            return;
        }
        l.last = (x, y);
        let (dyaw, dpitch) = look360::drag_to_angles(
            f64::from(dx),
            f64::from(dy),
            fov,
            f64::from(w),
            f64::from(h),
        );
        l.samples.push(Sample {
            t: now,
            dyaw,
            dpitch,
        });
        l.samples.retain(|s| now - s.t <= SAMPLE_KEEP);
        self.rotate(dyaw, dpitch);
    }

    /// Ends a drag. With `coast` the release speed becomes inertia. True when a drag was running.
    pub(crate) fn end_look(&mut self, coast: bool) -> bool {
        let Some(l) = self.look.take() else {
            return false;
        };
        crate::window::wndproc::set_look_cursor(false);
        // SAFETY: releasing our own capture (a no-op when it is already gone).
        unsafe {
            let _ = ReleaseCapture();
        }
        if coast && let Some(v) = Inertia::from_release(&l.samples, self.seconds()) {
            self.inertia = Some(v);
            self.inertia_t = Instant::now();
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
