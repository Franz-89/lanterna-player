//! Interaction with 360 degree videos: drag to look around (with inertia), zoom (wheel, pinch
//! and keys), keyboard rotation, the animated reset and the orientation sphere. Everything runs on the main
//! loop and talks to the player directly through its cheap, non-blocking view setters. Mirrors
//! `windows/src/view360/look_ui.rs`.

use std::rc::Rc;
use std::time::Instant;

use gtk::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::{Projection, ProjectionOverride, StereoLayout, ViewState};

use crate::app::state::{Inner, alive};
use crate::controls::layout;
use crate::controls::layout::Rect;
use crate::draw::anim::Target;
use crate::view360::orient_sphere;
use crate::view360::orient_sphere::OrientView;
use crate::{i18n, theme};
use lanterna_core::video360::look as look360;
use lanterna_core::video360::look::{Inertia, Sample};

/// Samples older than this are dropped from a drag (only the last 100 ms matter for the release).
const SAMPLE_KEEP: f64 = 0.25;

/// How often the subtitle of a 360 video is read from mpv.
const SUBTITLE_POLL: std::time::Duration = std::time::Duration::from_millis(120);

/// A drag that looks around a 360 video.
pub(crate) struct LookDrag {
    last: (f32, f32),
    samples: Vec<Sample>,
}

impl Inner {
    /// True when the open video is shown as a sphere.
    pub(crate) fn is_360(&self) -> bool {
        let s = self.s.borrow();
        s.projection.is_360() && s.profile.view360
    }

    /// A drag on the video turns the view of a 360 video; in Picture-in-Picture it moves the window
    /// instead (as on Windows, where the orientation sphere and the drag look go with the full window).
    pub(crate) fn drag_looks_around(&self) -> bool {
        self.is_360() && !crate::pip::is_pip()
    }

    fn seconds(&self) -> f64 {
        self.s.borrow().epoch.elapsed().as_secs_f64()
    }

    // ------------------------------------------------------------------ orientation sphere

    /// Pushes the current view to the orientation sphere (or hides it for a flat video).
    pub(crate) fn sync_orient(&self) {
        // The picture is projected by the host: a new view (or projection) needs a new draw.
        self.video.redraw();
        let view = if self.is_360() && !crate::pip::is_pip() {
            self.controller
                .player()
                .map(|p| p.view())
                .map(|v| OrientView {
                    yaw: v.yaw as f32,
                    pitch: v.pitch as f32,
                    roll: v.roll as f32,
                    fov: v.fov as f32,
                })
        } else {
            None
        };
        let changed = self.layer.with(|m| {
            let changed = m.orient != view;
            m.orient = view;
            if view.is_none() {
                m.orient_hot = false;
            }
            changed
        });
        if changed {
            self.layer.queue_draw();
        }
    }

    fn orient_rect(&self) -> Rect {
        let (w, panel_t, top) = (
            self.layer.width() as f32,
            self.layer.read(|m| m.reserve_t()),
            self.layer.read(|m| m.panel_top),
        );
        orient_sphere::rect(layout::content_width(w, panel_t), top)
    }

    /// Whether the controls are showing and the point is on the orientation sphere.
    pub(crate) fn orient_hit(&self, x: f32, y: f32) -> bool {
        let shown = {
            let s = self.s.borrow();
            s.controls_visible
                && self
                    .layer
                    .read(|m| m.orient.is_some() && m.controls_t >= 0.5)
        };
        shown && self.orient_rect().contains(x, y)
    }

    pub(crate) fn set_orient_hot(&self, hot: bool) {
        let changed = self.layer.with(|m| {
            let hot = hot && m.orient.is_some();
            std::mem::replace(&mut m.orient_hot, hot) != hot
        });
        if changed {
            self.layer.queue_draw();
        }
    }

    // ------------------------------------------------------------------ view changes

    /// Stops everything that moves the view by itself.
    pub(super) fn cancel_view_motion(&self) {
        let mut s = self.s.borrow_mut();
        s.inertia = None;
        if s.view_reset.take().is_some() {
            s.anim.cancel(Target::ViewReset);
        }
    }

    fn rotate(&self, dyaw: f64, dpitch: f64) {
        if let Some(p) = self.controller.player()
            && let Err(e) = p.rotate_view(dyaw, dpitch)
        {
            eprintln!("lanterna: rotate view: {e}");
        }
        self.sync_orient();
    }

    pub(crate) fn look_step(&self, yaw: i32, pitch: i32) {
        self.cancel_view_motion();
        self.rotate(
            f64::from(yaw) * look360::KEY_STEP_DEG,
            f64::from(pitch) * look360::KEY_STEP_DEG,
        );
    }

    /// Zooms by `factor` (> 1: narrower field of view) and shows the new field.
    pub(super) fn zoom_by(self: &Rc<Self>, factor: f64) {
        self.cancel_view_motion();
        let Some(p) = self.controller.player() else {
            return;
        };
        if let Err(e) = p.zoom_view(factor) {
            eprintln!("lanterna: zoom view: {e}");
        }
        let fov = p.view().fov;
        self.sync_orient();
        self.osd(
            {
                let degrees = look360::fov_degrees(fov);
                move || i18n::field_of_view(degrees)
            },
            theme::OSD_HOLD,
        );
    }

    /// Zooms by `steps` notches (positive: narrower field of view).
    pub(crate) fn zoom_steps(self: &Rc<Self>, steps: f64) {
        self.zoom_by(look360::ZOOM_STEP.powf(steps));
    }

    /// Back to the initial direction and field of view, animated.
    pub(crate) fn reset_view(self: &Rc<Self>) {
        if !self.is_360() {
            return;
        }
        self.cancel_view_motion();
        let Some(p) = self.controller.player() else {
            return;
        };
        let (from, to) = (p.view(), ViewState::initial(&p.projection()));
        if from == to {
            return;
        }
        self.s.borrow_mut().view_reset = Some((from, to));
        self.animate(Target::ViewReset, 1.0, theme::VIEW_RESET_ANIM);
    }

    /// One step of the reset animation; `t` is its eased progress.
    pub(crate) fn apply_view_reset(&self, t: f32) {
        let Some((from, to)) = self.s.borrow().view_reset else {
            return;
        };
        let Some(p) = self.controller.player() else {
            return;
        };
        if t >= 1.0 {
            self.s.borrow_mut().view_reset = None;
            let _ = p.reset_view();
        } else {
            let v = look360::lerp_view(&from, &to, f64::from(t));
            let _ = p.set_view(v.yaw, v.pitch, v.fov);
        }
        self.sync_orient();
    }

    /// A touchpad pinch on a 360 video or a flat picture: `scale` is the pinch so far (1 at the start).
    pub(crate) fn on_pinch(self: &Rc<Self>, scale: f64) {
        let image = self.can_image_zoom_pan();
        let model = self.model_open();
        if !(image || model || self.is_360()) || scale <= 0.0 {
            return;
        }
        let last = std::mem::replace(&mut self.s.borrow_mut().pinch_last, scale);
        let factor = scale / last;
        if (factor - 1.0).abs() > 1e-3 {
            if model {
                self.model_zoom_pinch(factor);
            } else if image {
                self.zoom_image_by_pinch(factor);
            } else {
                self.zoom_by(factor);
            }
        }
    }

    // ------------------------------------------------------------------ what the sphere needs from mpv

    /// Brings mpv's rendering in line with the projection: a stereo sphere is cropped to its first
    /// eye (only one is projected), and its subtitles are drawn by the layer, because mpv's own
    /// would be rendered into the flat picture and projected under the viewer.
    pub(crate) fn sync_render(self: &Rc<Self>) {
        let (is_360, stereo, (w, h)) = {
            let s = self.s.borrow();
            (s.projection.is_360(), s.projection.stereo, s.video_size)
        };
        let crop = match stereo {
            _ if !is_360 || w == 0 || h == 0 => None,
            StereoLayout::TopBottom => Some((w, (h / 2).max(1))),
            StereoLayout::LeftRight => Some(((w / 2).max(1), h)),
            StereoLayout::Mono => None,
        };
        let previous = std::mem::replace(&mut self.s.borrow_mut().crop, crop);
        if crop != previous {
            // Back to the whole picture when the crop goes away (even when there is no picture
            // to size it by, as for audio: an empty value is no crop).
            let value = match crop {
                Some((cw, ch)) => format!("{cw}x{ch}+0+0"),
                None if w > 0 && h > 0 => format!("{w}x{h}+0+0"),
                None => String::new(),
            };
            self.controller.set_mpv_option("video-crop", value);
        }
        self.video.set_video_size(crop.unwrap_or((w, h)));
        let was_hidden = std::mem::replace(&mut self.s.borrow_mut().sub_hidden, is_360);
        if is_360 != was_hidden {
            self.controller
                .set_mpv_option("sub-visibility", if is_360 { "no" } else { "yes" }.into());
            if is_360 {
                self.poll_subtitle();
            } else {
                self.layer.with(|m| m.subtitle.clear());
                self.layer.queue_draw();
            }
        }
    }

    /// Reads the subtitle text of a 360 video while its own rendering is off. The reads go through
    /// the player queue, one at a time, and one timer serves however often the mode flips.
    fn poll_subtitle(self: &Rc<Self>) {
        if self.s.borrow().sub_poll.is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let source = glib::timeout_add_local(SUBTITLE_POLL, move || {
            let mut flow = glib::ControlFlow::Break;
            alive(&weak, |i| {
                if !i.s.borrow().sub_hidden {
                    i.s.borrow_mut().sub_poll = None;
                    return;
                }
                flow = glib::ControlFlow::Continue;
                if std::mem::replace(&mut i.s.borrow_mut().sub_read, true) {
                    return;
                }
                let weak = Rc::downgrade(i);
                i.controller.read_properties(&["sub-text"], move |values| {
                    alive(&weak, |i| {
                        i.s.borrow_mut().sub_read = false;
                        let text = values.into_iter().next().flatten().unwrap_or_default();
                        if i.s.borrow().sub_hidden && i.layer.read(|m| m.subtitle != text) {
                            i.layer.with(|m| m.subtitle = text);
                            i.layer.queue_draw();
                        }
                    })
                });
            });
            flow
        });
        self.s.borrow_mut().sub_poll = Some(source);
    }

    // ------------------------------------------------------------------ 360 mode

    /// A 360 mode chosen from the menu (`None`: follow the file).
    pub(crate) fn set_projection_choice(self: &Rc<Self>, choice: Option<ProjectionOverride>) {
        self.s.borrow_mut().proj_choice = choice;
        self.controller.set_projection(choice);
        self.refresh_menu();
    }

    /// A new file: its projection from the player, and the manual choice forgotten.
    pub(crate) fn on_media_projection(self: &Rc<Self>, projection: Projection) {
        self.s.borrow_mut().proj_choice = None;
        self.end_look(false);
        self.cancel_view_motion();
        {
            let mut s = self.s.borrow_mut();
            s.projection = projection;
            // A sphere is never cropped: fill screen is off until the next toggle.
            s.fill_screen &= !projection.is_360();
        }
        self.sync_orient();
        self.sync_render();
        if projection.is_unsupported() {
            self.osd_warning(|| i18n::osd_360_unsupported().to_owned());
        }
    }

    /// Nothing is open any more.
    pub(crate) fn forget_projection(self: &Rc<Self>) {
        self.end_look(false);
        self.cancel_view_motion();
        {
            let mut s = self.s.borrow_mut();
            s.projection = Projection::flat();
            s.proj_choice = None;
        }
        self.sync_orient();
        self.sync_render();
    }

    /// The player reported a new projection for the open file.
    pub(crate) fn on_projection(self: &Rc<Self>, p: Projection) {
        // A late report for the video that was open before: this kind has no sphere.
        if !self.profile().view360 {
            return;
        }
        let was_360 = {
            let mut s = self.s.borrow_mut();
            s.fill_screen &= !p.is_360();
            std::mem::replace(&mut s.projection, p).is_360()
        };
        self.end_look(false);
        self.cancel_view_motion();
        self.sync_orient();
        self.sync_render();
        if p.is_360() != was_360 {
            self.osd(
                move || {
                    if p.is_360() {
                        i18n::osd_360_on().to_owned()
                    } else {
                        i18n::osd_360_off().to_owned()
                    }
                },
                theme::OSD_HOLD,
            );
        }
    }

    // ------------------------------------------------------------------ drag

    /// The press on the video moved past the drag threshold: start looking around from the press
    /// point.
    pub(crate) fn begin_look(&self, from: (f32, f32)) {
        self.cancel_view_motion();
        self.s.borrow_mut().look = Some(LookDrag {
            last: from,
            samples: Vec::new(),
        });
        self.overlay.set_cursor_from_name(Some("grabbing"));
    }

    /// The pointer moved during a drag.
    pub(crate) fn look_move(&self, x: f32, y: f32) {
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        let Some(fov) = self.controller.player().map(|p| p.view().fov) else {
            return;
        };
        let now = self.seconds();
        let (dyaw, dpitch) = {
            let mut s = self.s.borrow_mut();
            let Some(l) = s.look.as_mut() else { return };
            let (dx, dy) = (x - l.last.0, y - l.last.1);
            if dx == 0.0 && dy == 0.0 {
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
            (dyaw, dpitch)
        };
        self.rotate(dyaw, dpitch);
    }

    /// Ends a drag. With `coast` the release speed becomes inertia. True when a drag was running.
    pub(crate) fn end_look(self: &Rc<Self>, coast: bool) -> bool {
        let Some(l) = self.s.borrow_mut().look.take() else {
            return false;
        };
        {
            let s = self.s.borrow();
            if s.cursor_hidden {
                self.overlay.set_cursor_from_name(Some("none"));
            } else {
                self.overlay.set_cursor(None::<&gdk::Cursor>);
            }
        }
        if coast && let Some(v) = Inertia::from_release(&l.samples, self.seconds()) {
            {
                let mut s = self.s.borrow_mut();
                s.inertia = Some(v);
                s.inertia_t = Instant::now();
            }
            self.start_inertia();
        }
        true
    }

    fn start_inertia(self: &Rc<Self>) {
        if std::mem::replace(&mut self.s.borrow_mut().inertia_ticking, true) {
            return;
        }
        let weak = Rc::downgrade(self);
        self.layer.add_tick_callback(move |_, _| {
            let mut flow = glib::ControlFlow::Break;
            alive(&weak, |i| flow = i.tick_inertia());
            flow
        });
    }

    /// Advances the inertia by the time since the last frame.
    fn tick_inertia(&self) -> glib::ControlFlow {
        let step = {
            let mut s = self.s.borrow_mut();
            let Some(mut v) = s.inertia else {
                s.inertia_ticking = false;
                return glib::ControlFlow::Break;
            };
            let now = Instant::now();
            let dt = now.duration_since(s.inertia_t).as_secs_f64();
            s.inertia_t = now;
            let step = v.step(dt);
            s.inertia = v.is_moving().then_some(v);
            step
        };
        self.rotate(step.0, step.1);
        if self.s.borrow().inertia.is_some() {
            glib::ControlFlow::Continue
        } else {
            self.s.borrow_mut().inertia_ticking = false;
            glib::ControlFlow::Break
        }
    }
}
