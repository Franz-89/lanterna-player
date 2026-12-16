//! Room kept free under the subtitles, so a control bar drawn over the bottom of the video does not
//! cover them (see `Player::set_subtitle_bottom_reserve`).
//!
//! The lift uses mpv's `sub-pos` option. mpv passes `100 - sub-pos` to libass as the "line position":
//! libass then raises bottom-aligned lines by that percentage of the distance between the top of the
//! placement area and the line's bottom margin. Lines aligned to the top or the middle, and lines
//! placed with ASS tags (`\pos`, `\move`, clips), do not move, so signs stay where the author put
//! them. Image subtitles (PGS, DVD) are raised by mpv itself, by the same percentage of the picture
//! height, and only the parts in the lower half. `sub-pos` is honoured for ASS subtitles as long as
//! `sub-ass-override` is not `no` (the default is `scale`), and it never restyles them, unlike
//! `sub-margin-y`, which reaches ASS subtitles only with `sub-ass-override=force`.
//!
//! The placement area differs by subtitle kind, which is why the percentage depends on the track:
//! - plain text (SRT, WebVTT, ...): converted to ASS by mpv with `sub-use-margins=yes`, so the area is
//!   the whole view, black bars included, and the text sits near the bottom of the view;
//! - native ASS, styled teletext and image subtitles: the area is the picture, without the black bars,
//!   so a bar that fits inside the bottom black bar needs no lift at all.

/// What `sub-pos` is measured against for the selected subtitle track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SubAnchor {
    /// The whole view (plain text subtitles).
    View,
    /// The picture, without the black bars (ASS and image subtitles).
    Picture,
}

impl SubAnchor {
    /// The anchor mpv uses for a subtitle codec, as mpv names it in `track-list` (`None`: no track).
    pub(crate) fn for_codec(codec: Option<&str>) -> SubAnchor {
        match codec {
            // Native ASS (mpv's sd_ass treats only "ass" as native), styled teletext and the image
            // formats mpv's sd_lavc decodes.
            Some(
                "ass" | "dvb_teletext" | "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle" | "xsub"
                | "arib_caption",
            ) => SubAnchor::Picture,
            _ => SubAnchor::View,
        }
    }
}

/// mpv's `osd-dimensions`, in the video output's pixels: view height and black bars above and below
/// the picture. All zero while there is no video output.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct OsdDims {
    pub h: f64,
    pub mt: f64,
    pub mb: f64,
}

/// Height of the converted text subtitles' bottom margin as a share of the area they are placed in:
/// mpv gives them `MarginV = sub-margin-y * PlayResY / 720`.
fn text_margin_share(margin_y: f64) -> f64 {
    (margin_y / 720.0).clamp(0.0, 0.5)
}

/// The `sub-pos` that raises the bottom subtitle line by `fraction` of the view height, starting from
/// the configured `base_pos` and `margin_y` (`sub-margin-y`). `fraction` 0 gives `base_pos` back.
pub(crate) fn lifted_sub_pos(base_pos: f64, margin_y: f64, fraction: f64, anchor: SubAnchor, dims: OsdDims) -> f64 {
    if fraction <= 0.0 {
        return base_pos;
    }
    let (h, mt, mb) = (dims.h, dims.mt.max(0.0), dims.mb.max(0.0));
    let picture = h - mt - mb;
    let line_pos = if h <= 0.0 || picture <= 0.0 {
        // No video output yet: assume the picture fills the view (exact for plain text subtitles,
        // and for every kind when there are no black bars).
        fraction * 100.0 / (1.0 - text_margin_share(margin_y))
    } else {
        match anchor {
            SubAnchor::View => {
                // libass fits the text area to the picture's height when the bars are above and
                // below it, to the view's height otherwise.
                let fit = if mt + mb > 0.0 { picture } else { h };
                let span = h - text_margin_share(margin_y) * fit;
                fraction * h / span * 100.0
            }
            // The style's own bottom margin is unknown here, so the lift is a few percent short of
            // the request for ASS subtitles (callers keep a small gap above their bar).
            SubAnchor::Picture => (fraction * h - mb).max(0.0) / picture * 100.0,
        }
    };
    (base_pos - line_pos).clamp(0.0, 150.0)
}

/// State behind `Player::set_subtitle_bottom_reserve`, applied by the event thread.
#[derive(Debug, Default)]
pub(crate) struct SubReserve {
    /// Share of the view height to keep free under the subtitles, 0..=1.
    pub fraction: f64,
    /// The `sub-pos` must be recomputed and written.
    pub dirty: bool,
    /// `sub-pos` and `sub-margin-y` as configured, read before the first change.
    pub base: Option<(f64, f64)>,
    /// Last `sub-pos` written.
    pub applied: Option<f64>,
}

impl SubReserve {
    /// Stores a new reserve; `false` when nothing changed (no work to schedule).
    pub fn set(&mut self, fraction: f64) -> bool {
        if (self.fraction - fraction).abs() < 1e-6 {
            return false;
        }
        self.fraction = fraction;
        self.dirty = true;
        true
    }

    /// Something the lift depends on changed (track, view size): recompute when a lift is active.
    pub fn invalidate(&mut self) -> bool {
        if self.fraction > 0.0 {
            self.dirty = true;
        }
        self.dirty
    }
}

/// Share of `view_height` that `reserve` covers, 0..=1 (0 when `reserve` is 0 or less).
pub(crate) fn reserve_fraction(reserve: f64, view_height: f64) -> Option<f64> {
    if reserve <= 0.0 {
        return Some(0.0);
    }
    (view_height > 0.0).then(|| (reserve / view_height).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILL: OsdDims = OsdDims { h: 1000.0, mt: 0.0, mb: 0.0 };

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn zero_gives_the_configured_position_back() {
        assert!(close(lifted_sub_pos(100.0, 22.0, 0.0, SubAnchor::View, FILL), 100.0));
        assert!(close(lifted_sub_pos(95.0, 22.0, 0.0, SubAnchor::Picture, FILL), 95.0));
    }

    #[test]
    fn text_moves_by_the_share_of_the_view_minus_its_margin() {
        // Raise by 10 % of the view: libass moves by line_pos % of (view - margin).
        let pos = lifted_sub_pos(100.0, 22.0, 0.1, SubAnchor::View, FILL);
        let span = 1000.0 - 22.0 / 720.0 * 1000.0;
        assert!(close((100.0 - pos) / 100.0 * span, 100.0));
    }

    #[test]
    fn text_in_a_letterboxed_view_still_follows_the_view() {
        let dims = OsdDims { h: 1000.0, mt: 150.0, mb: 150.0 };
        let pos = lifted_sub_pos(100.0, 22.0, 0.1, SubAnchor::View, dims);
        let span = 1000.0 - 22.0 / 720.0 * 700.0;
        assert!(close((100.0 - pos) / 100.0 * span, 100.0));
    }

    #[test]
    fn picture_subtitles_use_the_picture_height_and_the_black_bar() {
        // Filling the view: 100 px of 1000 is 10 % of the picture.
        assert!(close(lifted_sub_pos(100.0, 22.0, 0.1, SubAnchor::Picture, FILL), 90.0));
        // A 150 px bottom bar already holds 100 px: no lift.
        let boxed = OsdDims { h: 1000.0, mt: 150.0, mb: 150.0 };
        assert!(close(lifted_sub_pos(100.0, 22.0, 0.1, SubAnchor::Picture, boxed), 100.0));
        // A 50 px bar holds half: the other 50 px are 50 / 900 of the picture.
        let thin = OsdDims { h: 1000.0, mt: 50.0, mb: 50.0 };
        assert!(close(lifted_sub_pos(100.0, 22.0, 0.1, SubAnchor::Picture, thin), 100.0 - 50.0 / 900.0 * 100.0));
    }

    #[test]
    fn unknown_size_assumes_the_picture_fills_the_view() {
        let a = lifted_sub_pos(100.0, 22.0, 0.1, SubAnchor::Picture, OsdDims::default());
        let b = lifted_sub_pos(100.0, 22.0, 0.1, SubAnchor::View, FILL);
        assert!(close(a, b));
    }

    #[test]
    fn result_stays_in_mpv_range() {
        assert!(close(lifted_sub_pos(100.0, 22.0, 1.0, SubAnchor::View, FILL), 0.0));
        assert!(close(lifted_sub_pos(150.0, 22.0, 0.0, SubAnchor::View, FILL), 150.0));
    }

    #[test]
    fn anchors_follow_mpv_decoders() {
        assert_eq!(SubAnchor::for_codec(Some("ass")), SubAnchor::Picture);
        assert_eq!(SubAnchor::for_codec(Some("hdmv_pgs_subtitle")), SubAnchor::Picture);
        assert_eq!(SubAnchor::for_codec(Some("subrip")), SubAnchor::View);
        assert_eq!(SubAnchor::for_codec(Some("webvtt")), SubAnchor::View);
        assert_eq!(SubAnchor::for_codec(None), SubAnchor::View);
    }

    #[test]
    fn reserve_is_a_share_of_the_view() {
        assert!(reserve_fraction(76.0, 760.0).is_some_and(|f| close(f, 0.1)));
        assert_eq!(reserve_fraction(0.0, 0.0), Some(0.0));
        assert_eq!(reserve_fraction(-3.0, 500.0), Some(0.0));
        assert_eq!(reserve_fraction(900.0, 500.0), Some(1.0));
        assert_eq!(reserve_fraction(10.0, 0.0), None);
    }

    #[test]
    fn repeated_values_schedule_nothing() {
        let mut r = SubReserve::default();
        assert!(!r.set(0.0));
        assert!(r.set(0.1));
        r.dirty = false;
        assert!(!r.set(0.1));
        assert!(r.invalidate());
        r.dirty = false;
        r.set(0.0);
        r.dirty = false;
        assert!(!r.invalidate());
    }
}
