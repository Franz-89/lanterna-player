//! Image zoom, pan and slideshow control on [`Player`].

use super::*;
use crate::image::{ImageView, ImageViewState, MpvImageProps};

fn valid_positive((w, h): (f64, f64)) -> bool {
    w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0
}

fn oriented_size((w, h): (f64, f64), rotate: u32) -> (f64, f64) {
    if rotate % 180 == 90 { (h, w) } else { (w, h) }
}

/// Parses `(dw, dh)` and effective clockwise rotation (`rotate`) from mpv's `video-params` node.
pub(super) fn size_from_video_params(node: &MpvNode) -> Option<((f64, f64), u32)> {
    let dw = node.get("dw").and_then(MpvNode::as_f64)?;
    let dh = node.get("dh").and_then(MpvNode::as_f64)?;
    if !valid_positive((dw, dh)) {
        return None;
    }
    let rotate = node
        .get("rotate")
        .and_then(MpvNode::as_i64)
        .unwrap_or(0)
        .rem_euclid(360) as u32;
    Some(((dw, dh), rotate))
}

/// Per-player image zoom/pan state. Protected by [`Shared::image_view`]; never held across mpv calls.
#[derive(Debug, Default)]
pub(super) struct ImageViewCtrl {
    pub(super) generation: u64,
    pub(super) is_image: bool,
    pub(super) loaded: bool,
    pub(super) first_frame: bool,
    pub(super) is_360: bool,
    pub(super) viewport: Option<(f64, f64)>,
    /// Unrotated display size `(dw, dh)` before `video-rotate`.
    pub(super) unrotated_size: Option<(f64, f64)>,
    /// File/EXIF rotation in clockwise degrees (0, 90, 180 or 270).
    pub(super) source_rotation: u32,
    /// Displayed size with rotation already applied.
    pub(super) image_size: Option<(f64, f64)>,
    pub(super) view: ImageView,
    /// Values currently applied to mpv's `file-local-options/video-zoom`, `video-pan-x`, `video-pan-y`.
    pub(super) applied: MpvImageProps,
    pub(super) dirty: bool,
}

impl ImageViewCtrl {
    /// True when the loaded file is an image not shown as a 360 view.
    pub(super) fn usable(&self) -> bool {
        self.loaded && self.is_image && !self.is_360
    }

    /// True when mpv zoom/pan properties belong to the active image (including during `on_preloaded`).
    pub(super) fn can_apply(&self) -> bool {
        self.is_image && !self.is_360
    }

    pub(super) fn prepare_image(
        &mut self,
        generation: u64,
        raw_size: (f64, f64),
        source_rotation: u32,
        is_360: bool,
    ) {
        self.generation = generation;
        self.is_image = true;
        self.loaded = false;
        self.first_frame = false;
        self.is_360 = is_360;
        self.source_rotation = source_rotation % 360;
        if valid_positive(raw_size) {
            self.unrotated_size = Some(raw_size);
            self.image_size = Some(oriented_size(raw_size, self.source_rotation));
        } else {
            self.unrotated_size = None;
            self.image_size = None;
        }
        self.view.reset();
        self.applied = MpvImageProps::ZERO;
        self.dirty = false;
    }

    pub(super) fn prepare_non_image(&mut self, generation: u64, is_360: bool) {
        self.generation = generation;
        self.is_image = false;
        self.loaded = false;
        self.first_frame = false;
        self.is_360 = is_360;
        self.source_rotation = 0;
        self.unrotated_size = None;
        self.image_size = None;
        self.view.reset();
        self.applied = MpvImageProps::ZERO;
        self.dirty = false;
    }

    pub(super) fn update_viewport(&mut self, vp: (f64, f64)) -> bool {
        if !valid_positive(vp) || self.viewport == Some(vp) {
            return false;
        }
        self.viewport = Some(vp);
        if let Some(img) = self.image_size {
            self.view.reclamp(img, vp);
        }
        self.can_apply()
    }

    pub(super) fn set_oriented_size(&mut self, unrotated: (f64, f64), total_rotation: u32) -> bool {
        if !valid_positive(unrotated) {
            return false;
        }
        let oriented = oriented_size(unrotated, total_rotation);
        self.unrotated_size = Some(unrotated);
        if self.image_size == Some(oriented) {
            return false;
        }
        self.image_size = Some(oriented);
        if let Some(vp) = self.viewport {
            self.view.reclamp(oriented, vp);
        }
        true
    }

    pub(super) fn desired_props(&self) -> Option<MpvImageProps> {
        if !self.can_apply() {
            return None;
        }
        let img = self.image_size?;
        let vp = self.viewport?;
        Some(self.view.mpv_props(img, vp))
    }

    pub(super) fn state(&self) -> Option<ImageViewState> {
        if !self.usable() {
            return None;
        }
        let img = self.image_size.unwrap_or((0.0, 0.0));
        let vp = self.viewport.unwrap_or((0.0, 0.0));
        Some(self.view.state(img, vp))
    }
}

impl Shared {
    pub(super) fn wake_events(&self) {
        *lock(&self.wake) = true;
        self.wake_cv.notify_one();
    }

    pub(super) fn notify_state_async(&self) {
        self.state_dirty.store(true, Ordering::SeqCst);
        self.wake_events();
    }

    pub(super) fn wake_view(&self) {
        *lock(&self.view_dirty) = true;
        self.view_cv.notify_one();
    }

    /// Pushes changed `file-local-options/video-zoom`, `-pan-x` and `-pan-y` to mpv.
    /// Caller must hold `self.v360_apply`.
    pub(super) fn apply_image_props_locked(&self) {
        let pending = {
            let mut iv = lock(&self.image_view);
            if !iv.can_apply() {
                iv.dirty = false;
                return;
            }
            let Some(desired) = iv.desired_props() else {
                iv.dirty = false;
                return;
            };
            let applied = iv.applied;
            iv.dirty = false;
            if desired.approx_eq(applied) {
                return;
            }
            (iv.generation, applied, desired)
        };
        let (generation, mut applied, desired) = pending;
        let set = |name: &str, prev: &mut f64, next: f64| {
            if (*prev - next).abs() > 1e-9 {
                match self.mpv.set_property_f64(name, next) {
                    Ok(()) => *prev = next,
                    Err(e) => log::warn!("cannot set {name}={next}: {e}"),
                }
            }
        };
        set(
            "file-local-options/video-zoom",
            &mut applied.video_zoom,
            desired.video_zoom,
        );
        set(
            "file-local-options/video-pan-x",
            &mut applied.video_pan_x,
            desired.video_pan_x,
        );
        set(
            "file-local-options/video-pan-y",
            &mut applied.video_pan_y,
            desired.video_pan_y,
        );
        let mut iv = lock(&self.image_view);
        if iv.generation == generation {
            iv.applied = applied;
        }
    }

    /// Clears any image zoom/pan before 360 mode saves `FORCED_OPTIONS`, so leaving 360 never
    /// restores an image's zoom onto a 2D image or a later video. Caller must hold `self.v360_apply`.
    pub(super) fn on_enter_360_locked(&self) {
        let (was_image, applied) = {
            let mut iv = lock(&self.image_view);
            iv.is_360 = true;
            iv.view.reset();
            iv.dirty = false;
            let applied = iv.applied;
            iv.applied = MpvImageProps::ZERO;
            (iv.is_image, applied)
        };
        if was_image {
            if applied.video_zoom.abs() > 1e-9 {
                let _ = self
                    .mpv
                    .set_property_f64("file-local-options/video-zoom", 0.0);
            }
            if applied.video_pan_x.abs() > 1e-9 {
                let _ = self
                    .mpv
                    .set_property_f64("file-local-options/video-pan-x", 0.0);
            }
            if applied.video_pan_y.abs() > 1e-9 {
                let _ = self
                    .mpv
                    .set_property_f64("file-local-options/video-pan-y", 0.0);
            }
        }
    }

    /// Restores Fit when leaving 360 mode on a loaded image. Caller must hold `self.v360_apply`.
    pub(super) fn on_leave_360_locked(&self) {
        let should_apply = {
            let mut iv = lock(&self.image_view);
            iv.is_360 = false;
            iv.view.reset();
            iv.applied = MpvImageProps::ZERO;
            iv.loaded && iv.is_image
        };
        if should_apply {
            self.apply_image_props_locked();
        }
    }

    pub(super) fn on_osd_dimensions(&self, value: &MpvNode) {
        let Some(w) = value.get("w").and_then(MpvNode::as_f64) else {
            return;
        };
        let Some(h) = value.get("h").and_then(MpvNode::as_f64) else {
            return;
        };
        self.set_viewport(w, h);
    }

    pub(super) fn set_viewport(&self, w: f64, h: f64) {
        let changed = {
            let mut iv = lock(&self.image_view);
            if !iv.update_viewport((w, h)) {
                return;
            }
            iv.dirty = true;
            true
        };
        if changed {
            self.wake_view();
        }
    }

    pub(super) fn on_video_params(&self, value: &MpvNode, from_restart: bool) {
        let Some(((dw, dh), rotate)) = size_from_video_params(value) else {
            return;
        };
        let wake = {
            let mut iv = lock(&self.image_view);
            if !iv.is_image {
                return;
            }
            if from_restart {
                iv.first_frame = true;
            } else if !iv.first_frame {
                return;
            }
            if !iv.set_oriented_size((dw, dh), rotate) {
                return;
            }
            if iv.can_apply() {
                iv.dirty = true;
                true
            } else {
                false
            }
        };
        if wake {
            self.wake_view();
        }
    }

    pub(super) fn on_image_rotated(&self, user_degrees: u32) {
        let wake = {
            let mut iv = lock(&self.image_view);
            if !iv.loaded || !iv.is_image {
                return;
            }
            iv.view.reset();
            if let Some(unrotated) = iv.unrotated_size {
                let total = combined_rotation(iv.source_rotation, user_degrees);
                iv.set_oriented_size(unrotated, total);
            }
            if iv.can_apply() {
                iv.dirty = true;
                true
            } else {
                false
            }
        };
        self.slideshow_interact();
        if wake {
            self.wake_view();
        }
    }

    fn update_image_view(&self, f: impl FnOnce(&mut ImageView, (f64, f64), (f64, f64))) {
        let acted = {
            let mut iv = lock(&self.image_view);
            if !iv.usable() {
                return;
            }
            if let (Some(img), Some(vp)) = (iv.image_size, iv.viewport) {
                let before = iv.view;
                f(&mut iv.view, img, vp);
                if iv.view != before {
                    iv.dirty = true;
                }
            } else {
                // Even without a known viewport, reset stays safe.
                f(&mut iv.view, (0.0, 0.0), (0.0, 0.0));
            }
            iv.dirty
        };
        self.slideshow_interact();
        if acted {
            self.wake_view();
        }
    }

    pub(super) fn slideshow_interact(&self) {
        let mut ss = lock(&self.slideshow);
        if ss.is_running() {
            ss.interact(Instant::now());
            drop(ss);
            self.wake_events();
        }
    }

    /// Stops the slideshow and updates `PlaybackState.slideshow`. Returns `true` if it was running.
    /// Caller may hold `self.file`.
    pub(super) fn stop_slideshow_locked(&self) -> bool {
        let mut ss = lock(&self.slideshow);
        if !ss.is_running() {
            return false;
        }
        ss.stop();
        lock(&self.state).slideshow = false;
        true
    }

    /// Advances the slideshow by one playlist entry on the event thread (without holding locks
    /// during file reads). Returns `true` if a next entry was loaded or attempted, `false` if the
    /// playlist reached its end and the slideshow stopped.
    pub(super) fn slideshow_step(&self) -> bool {
        let target = {
            let mut f = lock(&self.file);
            f.playlist
                .as_mut()
                .and_then(|pl| pl.next().map(Path::to_path_buf))
        };
        match target {
            Some(path) => {
                lock(&self.slideshow).hold();
                if let Err(e) = self.load(&path, None) {
                    log::warn!("slideshow could not open {}: {e}", path.display());
                    let mut ss = lock(&self.slideshow);
                    if ss.is_running() {
                        ss.shown(Instant::now(), Duration::ZERO);
                    }
                    drop(ss);
                    self.wake_events();
                }
                true
            }
            None => {
                if self.stop_slideshow_locked() {
                    self.notify_state();
                }
                false
            }
        }
    }

    pub(super) fn check_slideshow(&self) {
        let due = lock(&self.slideshow).due(Instant::now());
        if due {
            self.slideshow_step();
        }
    }
}

fn check_cursor(cursor: Option<(f64, f64)>) -> Result<()> {
    if let Some((x, y)) = cursor {
        check_finite(x)?;
        check_finite(y)?;
    }
    Ok(())
}

impl Player {
    /// Zooms the loaded image by `factor` (> 1 zooms in) around `cursor` (physical pixels from
    /// the viewport's top-left, or the centre when `None`). Cheap and coalesced on the view
    /// thread; does nothing (`Ok`) when no image is loaded or a 360 view is on.
    pub fn zoom_image(&self, factor: f64, cursor: Option<(f64, f64)>) -> Result<()> {
        check_finite(factor)?;
        if factor <= 0.0 {
            return Err(CoreError::InvalidArgument(
                "zoom factor must be positive".into(),
            ));
        }
        check_cursor(cursor)?;
        self.alive()?
            .update_image_view(|v, img, vp| v.zoom_by(factor, cursor, img, vp));
        Ok(())
    }

    /// Pans the loaded image by `(dx, dy)` physical pixels so the picture follows the pointer.
    /// Cheap and coalesced on the view thread; does nothing (`Ok`) when no image is loaded or a
    /// 360 view is on.
    pub fn pan_image(&self, dx: f64, dy: f64) -> Result<()> {
        check_finite(dx)?;
        check_finite(dy)?;
        self.alive()?
            .update_image_view(|v, img, vp| v.pan_by(dx, dy, img, vp));
        Ok(())
    }

    /// Toggles between Fit and actual size (1:1, or 2x when Fit is already 1:1) around `cursor`.
    /// Does nothing (`Ok`) when no image is loaded or a 360 view is on.
    pub fn toggle_image_actual_size(&self, cursor: Option<(f64, f64)>) -> Result<()> {
        check_cursor(cursor)?;
        self.alive()?
            .update_image_view(|v, img, vp| v.toggle_actual(cursor, img, vp));
        Ok(())
    }

    /// Resets the loaded image back to Fit with no pan. Does nothing (`Ok`) when no image is
    /// loaded or a 360 view is on.
    pub fn reset_image_view(&self) -> Result<()> {
        self.alive()?.update_image_view(|v, _, _| v.reset());
        Ok(())
    }

    /// Current zoom/pan state of the loaded image, or `None` when the loaded file is not an image
    /// or is shown as a 360 view.
    pub fn image_view(&self) -> Option<ImageViewState> {
        lock(&self.shared.image_view).state()
    }

    /// Starts or stops the slideshow. Starting requires a loaded image and a playlist with more
    /// than one entry; otherwise it stays off and returns `Ok(false)`.
    pub fn set_slideshow(&self, on: bool) -> Result<bool> {
        let s = self.alive()?;
        let now = Instant::now();
        let (changed, running) = {
            let f = lock(&s.file);
            let mut ss = lock(&s.slideshow);
            let was = ss.is_running();
            if on {
                if !was {
                    let can_start = f.loaded
                        && f.is_image()
                        && f.playlist.as_ref().is_some_and(|p| p.items().len() > 1);
                    if can_start {
                        ss.start(now);
                        ss.shown(now, f.image_min_duration());
                    }
                }
            } else {
                ss.stop();
            }
            let running = ss.is_running();
            let changed = running != was;
            if changed {
                lock(&s.state).slideshow = running;
            }
            (changed, running)
        };
        if changed {
            s.notify_state_async();
        } else if running {
            s.wake_events();
        }
        Ok(running)
    }

    /// Test hook: sets the viewport dimensions in physical pixels when running headless (`vo=null`),
    /// where mpv reports `osd-dimensions` as `0x0`.
    #[doc(hidden)]
    pub fn simulate_viewport(&self, width: f64, height: f64) {
        if let Ok(s) = self.alive() {
            s.set_viewport(width, height);
        }
    }
}
