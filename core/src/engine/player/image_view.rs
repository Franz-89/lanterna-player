//! Image zoom, pan and slideshow control on [`Player`].

use super::*;
use crate::image::edit::preview::View;
use crate::image::{ImageView, ImageViewState, MpvImageProps};

fn valid_positive((w, h): (f64, f64)) -> bool {
    w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0
}

fn oriented_size((w, h): (f64, f64), rotate: u32) -> (f64, f64) {
    if rotate % 180 == 90 { (h, w) } else { (w, h) }
}

/// How far, as a fraction of the long side, the shape of a preview of a camera file may differ from
/// the shape of the sensor's picture (the camera crops its previews a little differently).
const PINNED_SLACK: f64 = 0.03;

/// How many times the pixels of `logical` a picture of `size` has, when it is the same picture
/// drawn with other pixels: the same shape, within one logical pixel of rounding and `slack` (a
/// fraction of the logical long side).
fn pixel_ratio(logical: (f64, f64), size: (f64, f64), slack: f64) -> Option<f64> {
    let k = size.0.max(size.1) / logical.0.max(logical.1);
    let tolerance = (slack * logical.0.max(logical.1)).max(1.0);
    let same = |logical: f64, size: f64| (size / k - logical).abs() <= tolerance;
    (k.is_finite() && k > 0.0 && same(logical.0, size.0) && same(logical.1, size.1)).then_some(k)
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

/// The decoded pixels, `(w, h)`, of mpv's `video-params` node.
pub(super) fn decoded_size(node: &MpvNode) -> Option<(u32, u32)> {
    let side = |name: &str| {
        let v = node.get(name).and_then(MpvNode::as_i64)?;
        u32::try_from(v).ok().filter(|v| *v > 0)
    };
    Some((side("w")?, side("h")?))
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
    /// The logical size: displayed size with rotation already applied, in the pixels scale 1 refers
    /// to. mpv's zoom and pan are relative to its own fit, so while this size stays the same the
    /// picture does not move when a rendering with more pixels takes the place of the one shown.
    pub(super) image_size: Option<(f64, f64)>,
    /// How many times the logical pixels the picture mpv shows has (`None`: as many).
    pub(super) rendering_ratio: Option<f64>,
    /// The logical size was set by core from what the file holds (a camera file's sensor), not read
    /// from the picture shown: a rendering of the same picture may differ a little in shape (a
    /// preview is cropped by the camera) and is still taken for it.
    pub(super) pinned: bool,
    /// The clip of a motion photo is on screen: the size and rotation mpv reports are its own and
    /// must not become those of the picture.
    pub(super) motion_active: bool,
    pub(super) view: ImageView,
    /// The photo editor is open: the logical size is the one of the edited picture, not what mpv
    /// reports.
    pub(super) edit: Option<BeforeEdit>,
    /// The pixels of the picture an editing session was about, after it ended: what mpv still says
    /// about them may be of the session and changes nothing.
    pub(super) known_pixels: Option<(u32, u32)>,
    /// Values currently applied to mpv's `file-local-options/video-zoom`, `video-pan-x`, `video-pan-y`.
    pub(super) applied: MpvImageProps,
    pub(super) dirty: bool,
}

/// The view as it was before the photo editor opened.
#[derive(Debug)]
pub(super) struct BeforeEdit {
    view: ImageView,
    image_size: Option<(f64, f64)>,
    unrotated_size: Option<(f64, f64)>,
    rendering_ratio: Option<f64>,
    pinned: bool,
    /// The host places the picture itself: mpv draws it whole.
    host: bool,
}

impl ImageViewCtrl {
    /// The photo editor opens on a picture of `size` pixels.
    pub(super) fn begin_edit(&mut self, size: (u32, u32), host: bool) {
        self.edit = Some(BeforeEdit {
            view: self.view,
            image_size: self.image_size,
            unrotated_size: self.unrotated_size,
            rendering_ratio: self.rendering_ratio,
            pinned: self.pinned,
            host,
        });
        self.set_edit_size(size, false);
    }

    /// The edited picture has `size` pixels now. `fit`: another picture to look at, shown whole.
    pub(super) fn set_edit_size(&mut self, size: (u32, u32), fit: bool) {
        if self.edit.is_none() {
            return;
        }
        let size = (f64::from(size.0), f64::from(size.1));
        self.image_size = Some(size);
        self.dirty = true;
        if fit {
            self.view.reset();
        } else if let Some(vp) = self.viewport {
            self.view.reclamp(size, vp);
        }
    }

    /// The photo editor closed: the view is what it was. `pixels`: those of the picture mpv shows,
    /// when they are the same as before.
    pub(super) fn end_edit(&mut self, pixels: Option<(u32, u32)>) {
        let Some(before) = self.edit.take() else {
            return;
        };
        self.view = before.view;
        self.image_size = before.image_size;
        self.unrotated_size = before.unrotated_size;
        self.rendering_ratio = before.rendering_ratio;
        self.pinned = before.pinned;
        self.known_pixels = pixels.filter(|_| self.image_size.is_some());
        if let (Some(img), Some(vp)) = (self.image_size, self.viewport) {
            self.view.reclamp(img, vp);
        }
        self.dirty = true;
    }

    /// Where the picture lies in the viewport, on whole pixels as mpv places it.
    pub(super) fn on_surface(&self) -> Option<View> {
        let (image, surface) = (self.image_size?, self.viewport?);
        let [x, y, w, h] = self.view.rect(image, surface);
        let (left, top) = (x.round(), y.round());
        Some(View {
            picture: [
                left,
                top,
                ((x + w).round() - left).max(1.0),
                ((y + h).round() - top).max(1.0),
            ],
            surface,
        })
    }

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
        self.rendering_ratio = None;
        self.pinned = false;
        self.source_rotation = source_rotation % 360;
        self.motion_active = false;
        self.edit = None;
        self.known_pixels = None;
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
        self.rendering_ratio = None;
        self.pinned = false;
        self.motion_active = false;
        self.edit = None;
        self.known_pixels = None;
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

    /// The picture mpv shows has the unrotated size `unrotated`. A rendering of the same picture
    /// with other pixels leaves the logical size alone. Returns true when the logical size changed.
    pub(super) fn set_oriented_size(&mut self, unrotated: (f64, f64), total_rotation: u32) -> bool {
        if !valid_positive(unrotated) {
            return false;
        }
        let oriented = oriented_size(unrotated, total_rotation);
        let slack = if self.pinned { PINNED_SLACK } else { 0.0 };
        let ratio = self
            .image_size
            .and_then(|logical| pixel_ratio(logical, oriented, slack));
        self.rendering_ratio = ratio.filter(|k| (k - 1.0).abs() > 1e-9);
        if ratio.is_some() {
            return false;
        }
        self.set_logical_size(unrotated, total_rotation)
    }

    /// Sets the logical size from the unrotated one. Returns true when it changed.
    pub(super) fn set_logical_size(&mut self, unrotated: (f64, f64), total_rotation: u32) -> bool {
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
        if self.edit.as_ref().is_some_and(|e| e.host) {
            return Some(MpvImageProps::ZERO);
        }
        Some(self.view.mpv_props(img, vp))
    }

    /// What decides whether a drawing needs more pixels: how many screen pixels its long side
    /// covers, and the pixel size of the rendering shown (rotation applied). `None` while the size
    /// or the viewport is unknown.
    pub(super) fn drawing_basis(&self) -> Option<(f64, (u32, u32))> {
        let (img, vp) = (self.image_size?, self.viewport?);
        let covered = self.view.scale(img, vp) * img.0.max(img.1);
        let k = self.rendering_ratio.unwrap_or(1.0);
        let pixels = |side: f64| (side * k).round() as u32;
        Some((covered, (pixels(img.0), pixels(img.1))))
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
        self.view_unsettled();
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
        let options = lock(&self.still_options);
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
        drop(options);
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
            let _options = lock(&self.still_options);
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
        let (w, h) = match *lock(&self.surface) {
            Some((w, h)) => (f64::from(w), f64::from(h)),
            None => (w, h),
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
        let rotate = self.shown_turn(rotate);
        let wake = {
            let mut iv = lock(&self.image_view);
            if !iv.is_image || iv.motion_active {
                return;
            }
            iv.first_frame |= from_restart;
            let pixels = decoded_size(value);
            if iv.edit.is_some() {
                drop(iv);
                self.edit_rendering_shown(pixels);
                return;
            }
            if !iv.first_frame || (pixels.is_some() && iv.known_pixels == pixels) {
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
                iv.set_logical_size(unrotated, total);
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
        // Held before looking at the conversion of the next picture: a worker that ends meanwhile
        // releases the hold, and the step comes again.
        lock(&self.slideshow).hold();
        // A Blender file is being made ready: another step would stop Blender. The slideshow stays held until
        // the model shows (a model ends a slideshow) or the open is refused.
        if self.blend_preparing() {
            return true;
        }
        let target = {
            let f = lock(&self.file);
            let generation = f.generation;
            let waits = f
                .playlist
                .as_ref()
                .and_then(FolderPlaylist::peek_next)
                .is_some_and(|next| lock(&self.prefetch).wait_for(generation, next));
            if waits {
                return true;
            }
            drop(f);
            self.step_playlist(true, None)
        };
        match target {
            Some(path) => {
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
                        && !s.editing()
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

#[cfg(test)]
mod tests {
    use super::*;

    const VIEWPORT: (f64, f64) = (1000.0, 800.0);

    fn shown(size: (f64, f64)) -> ImageViewCtrl {
        let mut iv = ImageViewCtrl::default();
        iv.prepare_image(1, size, 0, false);
        iv.loaded = true;
        iv.first_frame = true;
        iv.update_viewport(VIEWPORT);
        iv
    }

    #[test]
    fn a_rendering_with_more_pixels_leaves_the_view_where_it_is() {
        let mut iv = shown((4096.0, 2048.0));
        iv.view
            .zoom_by(8.0, Some((300.0, 200.0)), (4096.0, 2048.0), VIEWPORT);
        iv.view.pan_by(40.0, -25.0, (4096.0, 2048.0), VIEWPORT);
        let (state, props) = (iv.state(), iv.desired_props());
        assert!(state.is_some_and(|s| !s.fit && s.pannable));

        for k in [2.0, 4.0] {
            assert!(!iv.set_oriented_size((4096.0 * k, 2048.0 * k), 0));
            assert_eq!(iv.image_size, Some((4096.0, 2048.0)));
            assert_eq!(iv.state(), state);
            assert_eq!(iv.desired_props(), props);
            let (covered, pixels) = iv.drawing_basis().unwrap();
            assert_eq!(pixels, (4096 * k as u32, 2048 * k as u32));
            assert!((covered - state.unwrap().scale * 4096.0).abs() < 1e-6);
        }
    }

    #[test]
    fn a_rounded_size_of_the_same_picture_is_still_the_same_picture() {
        let mut iv = shown((4096.0, 3071.0));
        assert!(!iv.set_oriented_size((8192.0, 6141.0), 0));
        assert_eq!(iv.image_size, Some((4096.0, 3071.0)));
        assert_eq!(iv.rendering_ratio, Some(2.0));
        // The rotation of the user turns the logical size, and the rendering follows it.
        assert!(iv.set_logical_size((4096.0, 3071.0), 90));
        assert_eq!(iv.image_size, Some((3071.0, 4096.0)));
        assert_eq!(iv.rendering_ratio, Some(2.0));
        assert_eq!(iv.drawing_basis().map(|b| b.1), Some((6142, 8192)));
    }

    #[test]
    fn a_pinned_size_takes_a_preview_cut_a_little_differently_for_the_same_picture() {
        let mut iv = shown((6000.0, 4000.0));
        // 640 x 424 is 3 hundredths off the shape of 6000 x 4000 in its short side.
        assert!(iv.set_oriented_size((640.0, 424.0), 0));
        assert_eq!(iv.image_size, Some((640.0, 424.0)));

        let mut iv = shown((6000.0, 4000.0));
        iv.pinned = true;
        assert!(!iv.set_oriented_size((640.0, 424.0), 0));
        assert_eq!(iv.image_size, Some((6000.0, 4000.0)));
        assert!(
            iv.rendering_ratio
                .is_some_and(|k| (k - 640.0 / 6000.0).abs() < 1e-9)
        );
        // The sensor's own picture, rotated by the file's orientation, is the same one too.
        assert!(!iv.set_oriented_size((4000.0, 6000.0), 90));
        assert_eq!(iv.rendering_ratio, None);
        // Another shape is not.
        assert!(iv.set_oriented_size((640.0, 640.0), 0));
        assert_eq!(iv.image_size, Some((640.0, 640.0)));
        // A load starts without it.
        iv.pinned = true;
        iv.prepare_image(2, (30.0, 20.0), 0, false);
        assert!(!iv.pinned);
    }

    #[test]
    fn another_shape_is_another_picture_and_updates_the_size() {
        let mut iv = shown((4096.0, 2048.0));
        iv.view.zoom_by(8.0, None, (4096.0, 2048.0), VIEWPORT);
        assert!(iv.set_oriented_size((8192.0, 2048.0), 0));
        assert_eq!(iv.image_size, Some((8192.0, 2048.0)));
        assert_eq!(iv.rendering_ratio, None);
        // A rendering that is not an enlargement of it is another picture too.
        assert!(iv.set_oriented_size((4096.0, 4096.0), 0));
        assert_eq!(iv.image_size, Some((4096.0, 4096.0)));
        assert_eq!(iv.rendering_ratio, None);
    }

    #[test]
    fn a_load_starts_with_the_pixels_it_has() {
        let mut iv = shown((100.0, 50.0));
        iv.set_oriented_size((200.0, 100.0), 0);
        assert_eq!(iv.rendering_ratio, Some(2.0));
        iv.prepare_image(2, (30.0, 20.0), 0, false);
        assert_eq!(iv.rendering_ratio, None);
        assert_eq!(iv.drawing_basis().map(|b| b.1), Some((30, 20)));
        iv.prepare_non_image(3, false);
        assert_eq!(iv.rendering_ratio, None);
    }

    #[test]
    fn the_basis_counts_the_real_pixels_of_the_rendering() {
        let mut iv = shown((4096.0, 2048.0));
        // Fit: the picture covers 1000 screen pixels along its long side.
        let (covered, pixels) = iv.drawing_basis().unwrap();
        assert!((covered - 1000.0).abs() < 1e-6);
        assert_eq!(pixels, (4096, 2048));
        iv.view.zoom_by(20.0, None, (4096.0, 2048.0), VIEWPORT);
        let scale = iv.view.scale((4096.0, 2048.0), VIEWPORT);
        assert!((iv.drawing_basis().unwrap().0 - scale * 4096.0).abs() < 1e-6);
    }
}
