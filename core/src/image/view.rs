//! Pure zoom and pan maths for image viewing (no libmpv dependency).

/// Zoom mode of an image: fitted to the viewport (without enlarging) or an explicit pixel scale.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Zoom {
    /// Fits the picture inside the viewport, never enlarging past 1:1 physical pixels.
    #[default]
    Fit,
    /// Explicit scale in screen pixels per image pixel (1.0 = actual size).
    Scale(f64),
}

/// Values handed to mpv's `file-local-options/video-zoom`, `video-pan-x` and `video-pan-y`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MpvImageProps {
    pub video_zoom: f64,
    pub video_pan_x: f64,
    pub video_pan_y: f64,
}

impl MpvImageProps {
    pub const ZERO: Self = Self {
        video_zoom: 0.0,
        video_pan_x: 0.0,
        video_pan_y: 0.0,
    };

    pub fn approx_eq(self, other: Self) -> bool {
        (self.video_zoom - other.video_zoom).abs() <= 1e-9
            && (self.video_pan_x - other.video_pan_x).abs() <= 1e-9
            && (self.video_pan_y - other.video_pan_y).abs() <= 1e-9
    }
}

/// Public snapshot of the loaded image's zoom and pan state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageViewState {
    /// Current scale in screen pixels per image pixel (1.0 = actual size).
    pub scale: f64,
    /// Whether the view is currently in Fit mode.
    pub fit: bool,
    /// Whether the picture extends beyond the viewport on at least one axis.
    pub pannable: bool,
}

/// Relative tolerance for snapping back to [`Zoom::Fit`] after floating-point round-trips.
const FIT_SNAP_EPS: f64 = 1e-9;

/// Minimum excess pixels over the viewport to consider an axis pannable.
const PANNABLE_EPS: f64 = 1e-6;

fn valid_size((w, h): (f64, f64)) -> bool {
    w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0
}

fn clean_zero(v: f64) -> f64 {
    if !v.is_finite() || v == 0.0 { 0.0 } else { v }
}

/// Scale that fits `image` inside `viewport`, shrinking large pictures and never enlarging small ones.
pub fn fit_scale(image: (f64, f64), viewport: (f64, f64)) -> f64 {
    if !valid_size(image) || !valid_size(viewport) {
        return 1.0;
    }
    let s = (viewport.0 / image.0).min(viewport.1 / image.1).min(1.0);
    if s.is_finite() && s > 0.0 { s } else { 1.0 }
}

/// Upper scale limit for a picture with the given `fit` scale.
pub fn max_scale(fit: f64) -> f64 {
    if !fit.is_finite() || fit <= 0.0 {
        return 8.0;
    }
    (32.0 * fit).max(8.0).max(1.0)
}

/// Zoom and pan state of a displayed image.
///
/// `pan` is the offset of the picture's centre from the viewport's centre, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageView {
    pub zoom: Zoom,
    pub pan: (f64, f64),
}

impl Default for ImageView {
    fn default() -> Self {
        Self {
            zoom: Zoom::Fit,
            pan: (0.0, 0.0),
        }
    }
}

impl ImageView {
    /// Resets to Fit with no pan.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Current scale in screen pixels per image pixel.
    pub fn scale(&self, image: (f64, f64), viewport: (f64, f64)) -> f64 {
        let fit = fit_scale(image, viewport);
        match self.zoom {
            Zoom::Fit => fit,
            Zoom::Scale(s) if s.is_finite() && s > 0.0 => s.clamp(fit.min(1.0), max_scale(fit)),
            Zoom::Scale(_) => fit,
        }
    }

    /// Whether the picture extends beyond the viewport on at least one axis.
    pub fn pannable(&self, image: (f64, f64), viewport: (f64, f64)) -> bool {
        if matches!(self.zoom, Zoom::Fit) || !valid_size(image) || !valid_size(viewport) {
            return false;
        }
        let s = self.scale(image, viewport);
        (s * image.0 - viewport.0) > PANNABLE_EPS || (s * image.1 - viewport.1) > PANNABLE_EPS
    }

    /// Public state snapshot for the current image and viewport sizes.
    pub fn state(&self, image: (f64, f64), viewport: (f64, f64)) -> ImageViewState {
        ImageViewState {
            scale: self.scale(image, viewport),
            fit: matches!(self.zoom, Zoom::Fit),
            pannable: self.pannable(image, viewport),
        }
    }

    /// Zooms by `factor` (> 1 zooms in, < 1 zooms out), keeping the image point under `cursor`
    /// (physical pixels from viewport top-left; viewport centre when `None`) stationary, then clamps.
    pub fn zoom_by(
        &mut self,
        factor: f64,
        cursor: Option<(f64, f64)>,
        image: (f64, f64),
        viewport: (f64, f64),
    ) {
        if !factor.is_finite() || factor <= 0.0 || !valid_size(image) || !valid_size(viewport) {
            return;
        }
        let old_scale = self.scale(image, viewport);
        self.zoom_to(old_scale * factor, cursor, image, viewport);
    }

    /// Fit -> 1.0 at `cursor` (or 2.0 when `fit_scale` is already 1.0); any other scale -> Fit.
    pub fn toggle_actual(
        &mut self,
        cursor: Option<(f64, f64)>,
        image: (f64, f64),
        viewport: (f64, f64),
    ) {
        match self.zoom {
            Zoom::Scale(_) => self.reset(),
            Zoom::Fit => {
                if !valid_size(image) || !valid_size(viewport) {
                    return;
                }
                let fit = fit_scale(image, viewport);
                let target = if fit >= 1.0 - FIT_SNAP_EPS { 2.0 } else { 1.0 };
                self.zoom_to(target, cursor, image, viewport);
            }
        }
    }

    /// Pans the picture by `(dx, dy)` physical pixels so it follows the pointer, then clamps.
    pub fn pan_by(&mut self, dx: f64, dy: f64, image: (f64, f64), viewport: (f64, f64)) {
        if !dx.is_finite() || !dy.is_finite() || !valid_size(image) || !valid_size(viewport) {
            return;
        }
        self.pan = (self.pan.0 + dx, self.pan.1 + dy);
        self.clamp_pan(image, viewport);
    }

    /// Re-clamps scale and pan after a viewport or image size change (Fit stays Fit).
    pub fn reclamp(&mut self, image: (f64, f64), viewport: (f64, f64)) {
        if !valid_size(image) || !valid_size(viewport) {
            return;
        }
        match self.zoom {
            Zoom::Fit => self.pan = (0.0, 0.0),
            Zoom::Scale(s) => {
                let fit = fit_scale(image, viewport);
                let min_s = fit.min(1.0);
                if !s.is_finite() || s <= min_s * (1.0 + FIT_SNAP_EPS) {
                    self.reset();
                } else {
                    self.zoom = Zoom::Scale(s.min(max_scale(fit)));
                    self.clamp_pan(image, viewport);
                }
            }
        }
    }

    /// Where the picture lies in the viewport, in physical pixels from its top left corner: left,
    /// top, width and height.
    pub fn rect(&self, image: (f64, f64), viewport: (f64, f64)) -> [f64; 4] {
        let scale = self.scale(image, viewport);
        let (w, h) = (scale * image.0, scale * image.1);
        [
            (viewport.0 - w) / 2.0 + self.pan.0,
            (viewport.1 - h) / 2.0 + self.pan.1,
            w,
            h,
        ]
    }

    /// Computes mpv's `video-zoom`, `video-pan-x` and `video-pan-y` for this view.
    pub fn mpv_props(&self, image: (f64, f64), viewport: (f64, f64)) -> MpvImageProps {
        if !valid_size(image) || !valid_size(viewport) {
            return MpvImageProps::ZERO;
        }
        let mpv_fit = (viewport.0 / image.0).min(viewport.1 / image.1);
        if !mpv_fit.is_finite() || mpv_fit <= 0.0 {
            return MpvImageProps::ZERO;
        }
        let scale = self.scale(image, viewport);
        let video_zoom = (scale / mpv_fit).log2();
        let disp_w = scale * image.0;
        let disp_h = scale * image.1;
        let pan_x = if disp_w > 0.0 {
            self.pan.0 / disp_w
        } else {
            0.0
        };
        let pan_y = if disp_h > 0.0 {
            self.pan.1 / disp_h
        } else {
            0.0
        };
        MpvImageProps {
            video_zoom: clean_zero(video_zoom),
            video_pan_x: clean_zero(pan_x),
            video_pan_y: clean_zero(pan_y),
        }
    }

    fn zoom_to(
        &mut self,
        target: f64,
        cursor: Option<(f64, f64)>,
        image: (f64, f64),
        viewport: (f64, f64),
    ) {
        let fit = fit_scale(image, viewport);
        let min_s = fit.min(1.0);
        if !target.is_finite() || target <= min_s * (1.0 + FIT_SNAP_EPS) {
            self.reset();
            return;
        }
        let old_scale = self.scale(image, viewport);
        let new_scale = target.min(max_scale(fit));
        let ratio = new_scale / old_scale;
        let offset = match cursor {
            Some((cx, cy)) if cx.is_finite() && cy.is_finite() => {
                (cx - viewport.0 * 0.5, cy - viewport.1 * 0.5)
            }
            _ => (0.0, 0.0),
        };
        self.pan = (
            offset.0 * (1.0 - ratio) + self.pan.0 * ratio,
            offset.1 * (1.0 - ratio) + self.pan.1 * ratio,
        );
        self.zoom = Zoom::Scale(new_scale);
        self.clamp_pan(image, viewport);
    }

    fn clamp_pan(&mut self, image: (f64, f64), viewport: (f64, f64)) {
        let s = self.scale(image, viewport);
        let max_x = ((s * image.0 - viewport.0) * 0.5).max(0.0);
        let max_y = ((s * image.1 - viewport.1) * 0.5).max(0.0);
        let px = if self.pan.0.is_finite() {
            self.pan.0
        } else {
            0.0
        };
        let py = if self.pan.1.is_finite() {
            self.pan.1
        } else {
            0.0
        };
        self.pan = (
            clean_zero(px.clamp(-max_x, max_x)),
            clean_zero(py.clamp(-max_y, max_y)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn fit_shrinks_large_pictures_and_never_enlarges_small_ones() {
        let vp = (1000.0, 800.0);
        assert!(approx(fit_scale((4000.0, 2000.0), vp), 0.25));
        assert!(approx(fit_scale((1000.0, 1600.0), vp), 0.5));
        assert!(approx(fit_scale((200.0, 150.0), vp), 1.0));
        assert!(approx(fit_scale((1000.0, 800.0), vp), 1.0));

        let view = ImageView::default();
        assert_eq!(view.zoom, Zoom::Fit);
        assert_eq!(view.pan, (0.0, 0.0));
        assert!(approx(view.scale((4000.0, 2000.0), vp), 0.25));
        assert!(approx(view.scale((200.0, 150.0), vp), 1.0));
        assert!(!view.pannable((4000.0, 2000.0), vp));
        assert!(!view.pannable((200.0, 150.0), vp));
    }

    #[test]
    fn toggle_actual_switches_between_fit_and_actual_or_double_for_small() {
        let vp = (1000.0, 800.0);
        let big = (4000.0, 2000.0);
        let mut view = ImageView::default();
        view.toggle_actual(None, big, vp);
        assert_eq!(view.zoom, Zoom::Scale(1.0));
        assert!(view.pannable(big, vp));
        view.toggle_actual(None, big, vp);
        assert_eq!(view.zoom, Zoom::Fit);
        assert_eq!(view.pan, (0.0, 0.0));

        // Small picture: fit_scale is already 1.0, so toggle jumps to 2.0.
        let small = (200.0, 150.0);
        view.toggle_actual(None, small, vp);
        assert_eq!(view.zoom, Zoom::Scale(2.0));
        assert!(!view.pannable(small, vp)); // 400x300 still fits inside 1000x800
        view.toggle_actual(None, small, vp);
        assert_eq!(view.zoom, Zoom::Fit);
    }

    #[test]
    fn zoom_keeps_point_under_cursor_for_zoom_in_and_out() {
        let vp = (1000.0, 800.0);
        let img = (2000.0, 1600.0);
        let mut view = ImageView::default();
        // Start at 2x so the image is 4000x3200 and there is plenty of pan room without clamping.
        view.zoom_by(4.0, None, img, vp);
        assert!(approx(view.scale(img, vp), 2.0));

        let cursor = (700.0, 300.0);
        let img_point_at = |v: &ImageView| {
            let s = v.scale(img, vp);
            (
                (cursor.0 - vp.0 * 0.5 - v.pan.0) / s,
                (cursor.1 - vp.1 * 0.5 - v.pan.1) / s,
            )
        };
        let before = img_point_at(&view);

        view.zoom_by(1.5, Some(cursor), img, vp);
        let after_in = img_point_at(&view);
        assert!(approx(before.0, after_in.0) && approx(before.1, after_in.1));

        view.zoom_by(0.75, Some(cursor), img, vp);
        let after_out = img_point_at(&view);
        assert!(approx(before.0, after_out.0) && approx(before.1, after_out.1));
    }

    #[test]
    fn pan_clamps_both_axes_and_centres_axes_smaller_than_viewport() {
        let vp = (1000.0, 800.0);
        // Wide image: at scale 0.5 -> 1500x400 (wider than viewport, shorter than viewport).
        let img = (3000.0, 800.0);
        let mut view = ImageView::default();
        view.zoom_by(1.5, None, img, vp); // fit=1/3, scale=0.5 -> 1500x400
        assert!(approx(view.scale(img, vp), 0.5));
        assert!(view.pannable(img, vp));

        view.pan_by(500.0, 500.0, img, vp);
        // max_pan_x = (1500 - 1000) / 2 = 250; height 400 <= 800 so y stays 0.
        assert!(approx(view.pan.0, 250.0));
        assert!(approx(view.pan.1, 0.0));

        view.pan_by(-1000.0, -500.0, img, vp);
        assert!(approx(view.pan.0, -250.0));
        assert!(approx(view.pan.1, 0.0));

        // Zoom in more so both axes overflow: scale 2.0 -> 6000x1600.
        view.zoom_by(4.0, None, img, vp);
        view.pan_by(10_000.0, 10_000.0, img, vp);
        assert!(approx(view.pan.0, (6000.0 - 1000.0) * 0.5));
        assert!(approx(view.pan.1, (1600.0 - 800.0) * 0.5));
        view.pan_by(-20_000.0, -20_000.0, img, vp);
        assert!(approx(view.pan.0, -(6000.0 - 1000.0) * 0.5));
        assert!(approx(view.pan.1, -(1600.0 - 800.0) * 0.5));
    }

    #[test]
    fn zooming_out_stops_at_fit_and_becomes_fit() {
        let vp = (1000.0, 800.0);
        let img = (2000.0, 1600.0);
        let mut view = ImageView::default();
        view.zoom_by(2.0, Some((800.0, 600.0)), img, vp);
        assert!(matches!(view.zoom, Zoom::Scale(_)));

        view.zoom_by(0.5, Some((800.0, 600.0)), img, vp);
        assert_eq!(view.zoom, Zoom::Fit);
        assert_eq!(view.pan, (0.0, 0.0));

        // Further zoom out stays at Fit.
        view.zoom_by(0.1, None, img, vp);
        assert_eq!(view.zoom, Zoom::Fit);
        assert_eq!(view.pan, (0.0, 0.0));

        // Max zoom caps at max(8.0, 32 * fit_scale).
        view.zoom_by(1000.0, None, img, vp);
        assert!(approx(view.scale(img, vp), 16.0)); // 32 * 0.5 = 16.0
        let small = (100.0, 100.0);
        let mut small_view = ImageView::default();
        small_view.zoom_by(1000.0, None, small, vp);
        assert!(approx(small_view.scale(small, vp), 32.0)); // 32 * 1.0 = 32.0
        let huge = (40_000.0, 40_000.0);
        let mut huge_view = ImageView::default();
        huge_view.zoom_by(100_000.0, None, huge, vp);
        assert!(approx(huge_view.scale(huge, vp), 8.0)); // 32 * 0.02 = 0.64 < 8.0 -> 8.0
    }

    #[test]
    fn resize_keeps_fit_and_reclamps_explicit_scale() {
        let img = (2000.0, 1000.0);
        let mut view = ImageView::default();
        view.reclamp(img, (500.0, 500.0));
        assert_eq!(view.zoom, Zoom::Fit);
        assert!(approx(view.scale(img, (500.0, 500.0)), 0.25));

        // Zoom to 0.5 in 500x500, pan to edge, then grow viewport to 1200x1000 (fit=0.6 > 0.5).
        view.zoom_by(2.0, None, img, (500.0, 500.0));
        view.pan_by(500.0, 0.0, img, (500.0, 500.0));
        assert!(approx(view.pan.0, 250.0));
        view.reclamp(img, (1200.0, 1000.0));
        assert_eq!(view.zoom, Zoom::Fit);
        assert_eq!(view.pan, (0.0, 0.0));
    }

    #[test]
    fn zero_and_non_finite_sizes_never_panic_or_produce_nan() {
        let bad = [
            (0.0, 100.0),
            (100.0, 0.0),
            (-10.0, 100.0),
            (f64::NAN, 100.0),
            (100.0, f64::INFINITY),
            (f64::NEG_INFINITY, f64::NAN),
        ];
        for sz in bad {
            assert!(fit_scale(sz, (800.0, 600.0)).is_finite());
            assert!(fit_scale((800.0, 600.0), sz).is_finite());
            let mut v = ImageView::default();
            v.zoom_by(2.0, Some((f64::NAN, 10.0)), sz, (800.0, 600.0));
            v.zoom_by(f64::NAN, None, (800.0, 600.0), (800.0, 600.0));
            v.pan_by(f64::INFINITY, 10.0, (800.0, 600.0), sz);
            v.toggle_actual(Some((f64::INFINITY, 0.0)), sz, (800.0, 600.0));
            v.reclamp(sz, (800.0, 600.0));
            let p = v.mpv_props(sz, (800.0, 600.0));
            assert!(
                p.video_zoom.is_finite() && p.video_pan_x.is_finite() && p.video_pan_y.is_finite()
            );
            let st = v.state(sz, (800.0, 600.0));
            assert!(st.scale.is_finite());
        }
        // Extreme valid sizes: 1x1 in 8000x8000 and 100000x1 in 100x100.
        let mut v = ImageView::default();
        let p_tiny = v.mpv_props((1.0, 1.0), (8000.0, 8000.0));
        assert!(approx(p_tiny.video_zoom, (1.0 / 8000.0_f64).log2()));
        let p_strip = v.mpv_props((100_000.0, 1.0), (100.0, 100.0));
        assert!(approx(p_strip.video_zoom, 0.0));
        v.zoom_by(10.0, Some((50.0, 50.0)), (100_000.0, 1.0), (100.0, 100.0));
        assert!(
            v.mpv_props((100_000.0, 1.0), (100.0, 100.0))
                .video_zoom
                .is_finite()
        );
    }

    #[test]
    fn mpv_props_match_mpv_fit_zoom_and_pan_conventions() {
        let vp = (1000.0, 800.0);
        // Large image at Fit: mpv's own fit matches fit_scale -> video-zoom = 0.
        let big = (4000.0, 2000.0);
        let mut view = ImageView::default();
        assert_eq!(view.mpv_props(big, vp), MpvImageProps::ZERO);

        // Large image at actual size (1.0): mpv_fit = 0.25, video-zoom = log2(4) = 2.0.
        view.toggle_actual(None, big, vp);
        let p = view.mpv_props(big, vp);
        assert!(approx(p.video_zoom, 2.0));
        assert!(approx(p.video_pan_x, 0.0));
        assert!(approx(p.video_pan_y, 0.0));

        // Pan by (+400, -200): pan_x = 400 / 4000 = 0.1, pan_y = -200 / 2000 = -0.1.
        view.pan_by(400.0, -200.0, big, vp);
        let p = view.mpv_props(big, vp);
        assert!(approx(p.video_pan_x, 0.1));
        assert!(approx(p.video_pan_y, -0.1));

        // Small image 200x200 in 1000x800: mpv_fit = 4.0, fit_scale = 1.0 -> video-zoom = log2(0.25) = -2.0.
        let small = (200.0, 200.0);
        let small_fit = ImageView::default().mpv_props(small, vp);
        assert!(approx(small_fit.video_zoom, -2.0));
        assert!(approx(small_fit.video_pan_x, 0.0));
        assert!(approx(small_fit.video_pan_y, 0.0));
    }
}
