//! Pure layout maths of the controls: rectangles, the responsive bottom bar, hit testing and the
//! slider geometry. Mirrors windows/src/controls/bottom_bar.rs and widgets.rs; no GTK in here, so it is
//! unit tested. All values are logical pixels.

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn inflate(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(
            self.x - dx,
            self.y - dy,
            self.w + 2.0 * dx,
            self.h + 2.0 * dy,
        )
    }
}

/// Identifies a control of the bottom bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WidgetId {
    Previous,
    PlayPause,
    Next,
    Elapsed,
    Seek,
    Total,
    Mute,
    Volume,
    Subtitles,
    /// The gear: opens the settings.
    Settings,
    /// Picture-in-Picture: shrinks the window to the small floating one.
    Pip,
    /// Cast to a TV: shown only while a TV is known, on the full bar.
    Cast,
    Fullscreen,
    /// Image mode: switches between Fit and actual size.
    Zoom,
    /// Image mode: turns the picture a quarter turn clockwise.
    Rotate,
    /// Image mode: starts or stops the slideshow.
    Slideshow,
    /// Picture-in-Picture: back to the normal window.
    Restore,
    /// Picture-in-Picture: close the window.
    Close,
    /// The button above the bar that skips an intro, recap, credits or preview (or undoes it).
    Skip,
    /// The button above the bar that plays the next episode, with its countdown.
    NextPlay,
}

/// Which set of controls the bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BarMode {
    #[default]
    Full,
    /// Picture-in-Picture: restore, play / pause and close only.
    Pip,
    /// Single row of controls to the right of the cover in the compact audio window.
    Audio,
    /// A picture: navigation, the playback of an animation, zoom, rotation and slideshow.
    Image,
}

impl BarMode {
    pub fn height(self) -> f32 {
        match self {
            BarMode::Full | BarMode::Image => theme::BAR_H,
            BarMode::Pip => theme::PIP_BAR_H,
            BarMode::Audio => theme::AUDIO_BAR_H,
        }
    }
}

/// Inputs to the responsive single-row layout of the bar.
#[derive(Debug, Clone, Copy)]
pub struct LayoutParams {
    pub width: f32,
    pub mode: BarMode,
    /// The Picture-in-Picture button may be shown (not for audio).
    pub pip_allowed: bool,
    pub cast: bool,
    /// The file can be played and paused (an animation; not a still picture).
    pub play_pause: bool,
    /// The file has a timeline: the times and the seek bar are shown.
    pub timeline: bool,
    /// How far the volume slider has opened, 0..1.
    pub volume_expand_t: f32,
    /// Widths of the two time labels, text and padding.
    pub elapsed_w: f32,
    pub total_w: f32,
}

impl Default for LayoutParams {
    fn default() -> Self {
        Self {
            width: theme::BAR_MAX_W,
            mode: BarMode::Full,
            pip_allowed: true,
            cast: false,
            play_pause: true,
            timeline: true,
            volume_expand_t: 0.0,
            elapsed_w: 48.0,
            total_w: 56.0,
        }
    }
}

/// Panel-local rectangles for a bar `width` wide, without the optional extras.
#[cfg(test)]
pub fn compute_layout(width: f32, mode: BarMode) -> Vec<(WidgetId, Rect)> {
    compute_layout_with(width, mode, false)
}

/// Like [`compute_layout`]; `cast` adds the cast button.
#[cfg(test)]
pub fn compute_layout_with(width: f32, mode: BarMode, cast: bool) -> Vec<(WidgetId, Rect)> {
    compute_layout_params(&LayoutParams {
        width,
        mode,
        cast,
        ..LayoutParams::default()
    })
}

/// One row, left to right: previous, play / pause, next, mute with the volume slider that opens on
/// hover, elapsed time, the seek bar taking what is left, total time, then subtitles, settings,
/// Picture-in-Picture, cast and full screen. When the bar narrows the optional controls go in a
/// fixed order: Picture-in-Picture, cast, total time, previous and next together, elapsed time.
/// The room of the open volume slider is always reserved, so hovering never moves anything.
///
/// In Picture-in-Picture the bar only has restore, play / pause and close. In the compact audio
/// window the buttons are smaller, there are no video buttons and the slider is shorter.
pub fn compute_layout_params(p: &LayoutParams) -> Vec<(WidgetId, Rect)> {
    use theme::*;
    let cy = p.mode.height() / 2.0;
    if p.mode == BarMode::Pip {
        let btn = |x: f32, w: f32, h: f32| Rect::new(x, cy - h / 2.0, w, h);
        return vec![
            (WidgetId::Restore, btn(6.0, BUTTON_SIZE, BUTTON_SIZE)),
            (
                WidgetId::PlayPause,
                btn((p.width - PLAY_SIZE) / 2.0, PLAY_SIZE, PLAY_SIZE),
            ),
            (
                WidgetId::Close,
                btn(p.width - 6.0 - BUTTON_SIZE, BUTTON_SIZE, BUTTON_SIZE),
            ),
        ];
    }

    let is_audio = p.mode == BarMode::Audio;
    let pad = if is_audio { 6.0 } else { BAR_PAD };
    let btn_s = if is_audio { 32.0 } else { BUTTON_SIZE };
    let play_s = if is_audio { 36.0 } else { PLAY_SIZE };
    let btn_gap = BAR_BUTTON_GAP;
    let group_gap = if is_audio { 4.0 } else { 8.0 };
    let vol_max = if is_audio { 48.0 } else { BAR_VOLUME_W };
    let vol_gap = 4.0;
    let seek_gap = pad + BAR_KNOB_HOVER_R;
    let show_video_right = !is_audio;
    let elapsed_w = p.elapsed_w.max(36.0);
    let total_w = p.total_w.max(40.0);

    let mut show_pip = show_video_right && p.pip_allowed;
    let mut show_cast = p.cast;
    let mut show_total = true;
    let mut show_skip = true;
    let mut show_elapsed = true;

    let right_width = |pip: bool, cast: bool| -> f32 {
        if show_video_right {
            let count = 3 + usize::from(pip) + usize::from(cast);
            count as f32 * btn_s + (count - 1) as f32 * btn_gap
        } else if cast {
            btn_s
        } else {
            0.0
        }
    };

    let required =
        |skip: bool, elapsed: bool, total: bool, pip: bool, cast: bool, vol_w: f32| -> f32 {
            let transport_w = if skip {
                btn_s + btn_gap + play_s + btn_gap + btn_s
            } else {
                play_s
            };
            let left_w = transport_w
                + group_gap
                + btn_s
                + if vol_w > 0.0 { vol_gap + vol_w } else { 0.0 }
                + if elapsed { group_gap + elapsed_w } else { 0.0 };
            let rw = right_width(pip, cast);
            let after_seek = if total {
                seek_gap + total_w + if rw > 0.0 { group_gap + rw } else { 0.0 } + pad
            } else if rw > 0.0 {
                seek_gap + rw + pad
            } else {
                seek_gap
            };
            pad + left_w + seek_gap + SEEK_MIN_W + after_seek
        };

    let fits = |skip: bool, elapsed: bool, total: bool, pip: bool, cast: bool| -> bool {
        required(skip, elapsed, total, pip, cast, vol_max) <= p.width + 0.01
    };

    if show_pip && !fits(show_skip, show_elapsed, show_total, show_pip, show_cast) {
        show_pip = false;
    }
    if show_cast && !fits(show_skip, show_elapsed, show_total, show_pip, show_cast) {
        show_cast = false;
    }
    if !fits(show_skip, show_elapsed, show_total, show_pip, show_cast) {
        show_total = false;
    }
    if !fits(show_skip, show_elapsed, show_total, show_pip, show_cast) {
        show_skip = false;
    }
    if !fits(show_skip, show_elapsed, show_total, show_pip, show_cast) {
        show_elapsed = false;
    }

    let vol_w_target = vol_max * p.volume_expand_t.clamp(0.0, 1.0);
    let vol_w = if vol_w_target > 0.0 {
        let used_no_vol = required(
            show_skip,
            show_elapsed,
            show_total,
            show_pip,
            show_cast,
            0.0,
        );
        let free = (p.width - used_no_vol - vol_gap).max(0.0);
        vol_w_target.min(free)
    } else {
        0.0
    };

    let box_at = |x: f32, side: f32| Rect::new(x, cy - side / 2.0, side, side);
    let mut out = Vec::new();
    let mut x = pad;
    if show_skip {
        out.push((WidgetId::Previous, box_at(x, btn_s)));
        x += btn_s + btn_gap;
    }
    out.push((WidgetId::PlayPause, box_at(x, play_s)));
    x += play_s;
    if show_skip {
        x += btn_gap;
        out.push((WidgetId::Next, box_at(x, btn_s)));
        x += btn_s;
    }
    x += group_gap;
    out.push((WidgetId::Mute, box_at(x, btn_s)));
    x += btn_s;
    if vol_w >= 8.0 {
        out.push((
            WidgetId::Volume,
            Rect::new(
                x + vol_gap,
                cy - VOLUME_TRACK_H / 2.0,
                vol_w,
                VOLUME_TRACK_H,
            ),
        ));
    }
    if vol_w > 0.0 {
        x += vol_gap + vol_w;
    }
    if show_elapsed {
        x += group_gap;
        out.push((WidgetId::Elapsed, Rect::new(x, cy - 16.0, elapsed_w, 32.0)));
        x += elapsed_w;
    }
    let seek_x = x + seek_gap;

    let rw = right_width(show_pip, show_cast);
    let mut rx = p.width - pad;
    if rw > 0.0 {
        let mut r_start = rx - rw;
        if show_video_right {
            out.push((WidgetId::Subtitles, box_at(r_start, btn_s)));
            r_start += btn_s + btn_gap;
            out.push((WidgetId::Settings, box_at(r_start, btn_s)));
            r_start += btn_s + btn_gap;
            if show_pip {
                out.push((WidgetId::Pip, box_at(r_start, btn_s)));
                r_start += btn_s + btn_gap;
            }
            if show_cast {
                out.push((WidgetId::Cast, box_at(r_start, btn_s)));
                r_start += btn_s + btn_gap;
            }
            out.push((WidgetId::Fullscreen, box_at(r_start, btn_s)));
        } else if show_cast {
            out.push((WidgetId::Cast, box_at(r_start, btn_s)));
        }
        rx -= rw + if show_total { group_gap } else { seek_gap };
    }
    if show_total {
        rx -= total_w;
        out.push((WidgetId::Total, Rect::new(rx, cy - 16.0, total_w, 32.0)));
        rx -= seek_gap;
    } else if rw == 0.0 {
        rx -= BAR_KNOB_HOVER_R;
    }
    let seek_w = (rx - seek_x).max(0.0);
    out.push((
        WidgetId::Seek,
        Rect::new(seek_x, cy - SEEK_TRACK_H / 2.0, seek_w, SEEK_TRACK_H),
    ));
    out
}

/// The width of the bar and the rectangles of its controls. Only the image bar without a timeline
/// is narrower than `p.width`: it is as wide as what it holds, and the caller centres it.
pub fn compute_layout_with_width(p: &LayoutParams) -> (f32, Vec<(WidgetId, Rect)>) {
    if p.mode == BarMode::Image {
        compute_image_layout(p)
    } else {
        (p.width, compute_layout_params(p))
    }
}

/// The bar of a picture, left to right: previous, next, play / pause (animations), the elapsed
/// time, the seek bar and the total time (animations with a length), then zoom, rotate, slideshow,
/// settings and full screen. When the bar narrows the optional controls go in a fixed order: total
/// time, elapsed time, rotate, zoom, previous and next together.
fn compute_image_layout(p: &LayoutParams) -> (f32, Vec<(WidgetId, Rect)>) {
    use theme::*;
    let cy = p.mode.height() / 2.0;
    let pad = BAR_PAD;
    let btn_s = BUTTON_SIZE;
    let play_s = PLAY_SIZE;
    let btn_gap = BAR_BUTTON_GAP;
    let group_gap = 8.0;
    let seek_gap = pad + BAR_KNOB_HOVER_R;
    let elapsed_w = p.elapsed_w.max(36.0);
    let total_w = p.total_w.max(40.0);

    let mut show_total = p.timeline;
    let mut show_elapsed = p.timeline;
    let mut show_rotate = true;
    let mut show_zoom = true;
    let mut show_skip = true;

    let left_width = |skip: bool| -> f32 {
        let mut w = 0.0;
        if skip {
            w += btn_s + btn_gap + btn_s;
        }
        if p.play_pause {
            if skip {
                w += btn_gap;
            }
            w += play_s;
        }
        w
    };
    let right_width = |zoom: bool, rotate: bool| -> f32 {
        let count = 3 + usize::from(zoom) + usize::from(rotate);
        count as f32 * btn_s + (count - 1) as f32 * btn_gap
    };
    let required = |skip: bool, elapsed: bool, total: bool, zoom: bool, rotate: bool| -> f32 {
        let lw = left_width(skip);
        let rw = right_width(zoom, rotate);
        if p.timeline {
            let before_seek = lw
                + if elapsed {
                    (if lw > 0.0 { group_gap } else { 0.0 }) + elapsed_w
                } else {
                    0.0
                };
            let after_seek = if total {
                seek_gap + total_w + group_gap + rw + pad
            } else {
                seek_gap + rw + pad
            };
            let before_gap = if before_seek > 0.0 {
                seek_gap
            } else {
                BAR_KNOB_HOVER_R
            };
            pad + before_seek + before_gap + SEEK_MIN_W + after_seek
        } else {
            let mid_gap = if lw > 0.0 { group_gap } else { 0.0 };
            pad + lw + mid_gap + rw + pad
        }
    };
    let fits = |skip: bool, elapsed: bool, total: bool, zoom: bool, rotate: bool| -> bool {
        required(skip, elapsed, total, zoom, rotate) <= p.width + 0.01
    };

    if show_total && !fits(show_skip, show_elapsed, show_total, show_zoom, show_rotate) {
        show_total = false;
    }
    if show_elapsed && !fits(show_skip, show_elapsed, show_total, show_zoom, show_rotate) {
        show_elapsed = false;
    }
    if show_rotate && !fits(show_skip, show_elapsed, show_total, show_zoom, show_rotate) {
        show_rotate = false;
    }
    if show_zoom && !fits(show_skip, show_elapsed, show_total, show_zoom, show_rotate) {
        show_zoom = false;
    }
    if show_skip && !fits(show_skip, show_elapsed, show_total, show_zoom, show_rotate) {
        show_skip = false;
    }

    let bar_w = if p.timeline {
        p.width
    } else {
        required(show_skip, show_elapsed, show_total, show_zoom, show_rotate).min(p.width)
    };

    let box_at = |x: f32, side: f32| Rect::new(x, cy - side / 2.0, side, side);
    let mut out = Vec::new();
    let mut x = pad;
    let mut left_any = false;
    if show_skip {
        out.push((WidgetId::Previous, box_at(x, btn_s)));
        x += btn_s + btn_gap;
        out.push((WidgetId::Next, box_at(x, btn_s)));
        x += btn_s;
        left_any = true;
    }
    if p.play_pause {
        if left_any {
            x += btn_gap;
        }
        out.push((WidgetId::PlayPause, box_at(x, play_s)));
        x += play_s;
        left_any = true;
    }

    if p.timeline {
        if show_elapsed {
            if left_any {
                x += group_gap;
            }
            out.push((WidgetId::Elapsed, Rect::new(x, cy - 16.0, elapsed_w, 32.0)));
            x += elapsed_w;
            left_any = true;
        }
        let seek_x = x + if left_any { seek_gap } else { BAR_KNOB_HOVER_R };
        let rw = right_width(show_zoom, show_rotate);
        let mut rx = bar_w - pad;
        let mut r_start = rx - rw;
        if show_zoom {
            out.push((WidgetId::Zoom, box_at(r_start, btn_s)));
            r_start += btn_s + btn_gap;
        }
        if show_rotate {
            out.push((WidgetId::Rotate, box_at(r_start, btn_s)));
            r_start += btn_s + btn_gap;
        }
        out.push((WidgetId::Slideshow, box_at(r_start, btn_s)));
        r_start += btn_s + btn_gap;
        out.push((WidgetId::Settings, box_at(r_start, btn_s)));
        r_start += btn_s + btn_gap;
        out.push((WidgetId::Fullscreen, box_at(r_start, btn_s)));
        rx -= rw + if show_total { group_gap } else { seek_gap };
        if show_total {
            rx -= total_w;
            out.push((WidgetId::Total, Rect::new(rx, cy - 16.0, total_w, 32.0)));
            rx -= seek_gap;
        }
        let seek_w = (rx - seek_x).max(0.0);
        out.push((
            WidgetId::Seek,
            Rect::new(seek_x, cy - SEEK_TRACK_H / 2.0, seek_w, SEEK_TRACK_H),
        ));
    } else {
        if left_any {
            x += group_gap;
        }
        if show_zoom {
            out.push((WidgetId::Zoom, box_at(x, btn_s)));
            x += btn_s + btn_gap;
        }
        if show_rotate {
            out.push((WidgetId::Rotate, box_at(x, btn_s)));
            x += btn_s + btn_gap;
        }
        out.push((WidgetId::Slideshow, box_at(x, btn_s)));
        x += btn_s + btn_gap;
        out.push((WidgetId::Settings, box_at(x, btn_s)));
        x += btn_s + btn_gap;
        out.push((WidgetId::Fullscreen, box_at(x, btn_s)));
    }
    (bar_w, out)
}

/// Height of the bar, `pip` for the compact one of Picture-in-Picture.
pub fn bar_height(pip: bool) -> f32 {
    if pip { theme::PIP_BAR_H } else { theme::BAR_H }
}

/// Distance from the bar to the bottom and side edges of the window.
pub fn bar_margin(pip: bool) -> f32 {
    if pip {
        theme::PIP_BAR_MARGIN
    } else {
        theme::BAR_MARGIN
    }
}

/// Width of the bar for a window `client_w` wide.
pub fn bar_width(client_w: f32, pip: bool) -> f32 {
    let max = if pip {
        theme::PIP_BAR_MAX_W
    } else {
        theme::BAR_MAX_W
    };
    (client_w - 2.0 * bar_margin(pip)).clamp(0.0, max)
}

/// Width of the video area left of the side panel while it is open (`panel_t` is 1) or sliding:
/// the bar, the tooltip and the centred feedback lay out within it.
pub fn content_width(client_w: f32, panel_t: f32) -> f32 {
    (client_w - (theme::SETTINGS_W + theme::SETTINGS_INSET) * panel_t.clamp(0.0, 1.0)).max(0.0)
}

/// Width of the bar with the side panel at `panel_t`: it shrinks to the room left, but never below
/// what the window itself could hold of the minimum.
pub fn bar_width_with_panel(client_w: f32, panel_t: f32, pip: bool) -> f32 {
    let width = bar_width(content_width(client_w, panel_t), pip);
    if panel_t > 0.0 {
        width.max(theme::BAR_FULL_MIN_W.min(bar_width(client_w, pip)))
    } else {
        width
    }
}

/// mpv's default `sub-pos`: subtitles at the very bottom.
pub const SUB_POS_DEFAULT: i64 = 100;

/// The `sub-pos` the core sets for an inset (same arithmetic as the core's
/// `subtitle_pos_for_inset`, margin of 22 px at 720 p): lets the controls send only when the
/// player would actually move the subtitles.
pub fn sub_pos_for_inset(inset_px: Option<u32>, window_height_px: u32) -> i64 {
    let Some(inset) = inset_px.filter(|_| window_height_px > 0) else {
        return SUB_POS_DEFAULT;
    };
    let h = f64::from(window_height_px);
    let raise = f64::from(inset) - 22.0 * h / 720.0;
    if raise <= 0.0 {
        return SUB_POS_DEFAULT;
    }
    (100.0 - (raise * 100.0 / h).ceil()).clamp(0.0, 100.0) as i64
}

/// Where the side panel sits when fully shown: on the right edge, `top` below the window top (the
/// header bar, when it is on screen), `SETTINGS_INSET` from the edges.
pub fn panel_rect(client_w: f32, client_h: f32, top: f32, panel_w: f32) -> Rect {
    let inset = theme::SETTINGS_INSET;
    Rect::new(
        client_w - panel_w - inset,
        top + inset,
        panel_w,
        (client_h - top - 2.0 * inset).max(0.0),
    )
}

/// Tallest the gear panel may be: `GEAR_MAX_H_FRACTION` of the window, and never up into the
/// header (`top`) or the inset above the bar's top (`bar_top`).
pub fn gear_max_height(client_h: f32, bar_top: f32, top: f32) -> f32 {
    let room = (bar_top - theme::GEAR_GAP - top - theme::SETTINGS_INSET).max(0.0);
    (client_h * theme::GEAR_MAX_H_FRACTION).min(room)
}

/// Where the gear panel sits: `GEAR_GAP` above the bar and aligned to the bar's right edge, kept
/// `SETTINGS_INSET` from the window edges and below the header (`top`).
pub fn gear_rect(client_w: f32, bar: Rect, top: f32, height: f32) -> Rect {
    let w = theme::GEAR_W;
    let inset = theme::SETTINGS_INSET;
    let x = (bar.right() - w).clamp(inset, (client_w - inset - w).max(inset));
    let y = (bar.y - theme::GEAR_GAP - height).max(top + inset);
    Rect::new(x, y, w, height)
}

/// The bar in window coordinates, without the slide of its fade.
pub fn bar_rect(client_w: f32, client_h: f32, panel_t: f32, pip: bool) -> Rect {
    let w = bar_width_with_panel(client_w, panel_t, pip);
    let content = content_width(client_w, panel_t);
    Rect::new(
        ((content - w) / 2.0).round().max(0.0),
        (client_h - bar_margin(pip) - bar_height(pip)).round(),
        w,
        bar_height(pip),
    )
}

// ---------------------------------------------------------------------------------- audio window

/// Side of the square cover in the compact audio window, whose content area is `h` tall.
pub fn audio_cover_side(h: f32) -> f32 {
    (h - 2.0 * theme::AUDIO_PAD).max(0.0)
}

/// Width of the bar in the compact audio window (content area `w` x `h`): what the cover and the
/// three paddings leave.
pub fn audio_bar_width(w: f32, h: f32) -> f32 {
    (w - 3.0 * theme::AUDIO_PAD - audio_cover_side(h)).max(0.0)
}

/// The bar of the compact audio window in content coordinates: bottom right, one padding from
/// the edges.
pub fn audio_bar_rect(w: f32, h: f32) -> Rect {
    let bar_w = audio_bar_width(w, h);
    Rect::new(
        (w - theme::AUDIO_PAD - bar_w).round().max(0.0),
        (h - theme::AUDIO_PAD - theme::AUDIO_BAR_H).round(),
        bar_w,
        theme::AUDIO_BAR_H,
    )
}

/// Where the cover and the texts of an audio file sit, in content coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioGeometry {
    /// The block the cover and the texts live in.
    pub bounds: Rect,
    /// Block-local rectangles.
    pub cover: Rect,
    pub title: Rect,
    pub details: Option<Rect>,
    /// Full screen: the texts are centred under the cover.
    pub centered: bool,
}

/// Cover, title and details for a content area `w` x `h`. `compact` is the small window (cover at
/// the left, texts above the bar); otherwise the full-screen view (big cover centred, texts under
/// it, above the bar). `details` tells whether there is a second line.
pub fn audio_geometry(w: f32, h: f32, compact: bool, details: bool) -> AudioGeometry {
    let pad = theme::AUDIO_PAD;
    let title_h = 26.0;
    let details_h = 20.0;
    if compact {
        let side = audio_cover_side(h);
        let bounds = Rect::new(pad, pad, (w - 2.0 * pad).max(0.0), side);
        let x = side + pad;
        let text_w = (bounds.w - x).max(0.0);
        return AudioGeometry {
            bounds,
            cover: Rect::new(0.0, 0.0, side, side),
            title: Rect::new(
                x,
                if details { 6.0 } else { 6.0 + details_h / 2.0 },
                text_w,
                title_h,
            ),
            details: details.then_some(Rect::new(x, 6.0 + title_h, text_w, details_h)),
            centered: false,
        };
    }
    let side = w.min(h) * theme::AUDIO_COVER_FRACTION;
    let width = (w - 2.0 * pad).clamp(side, side.max(560.0));
    let title_y = side + 12.0;
    let height = title_y + title_h + if details { details_h } else { 0.0 };
    let bottom = h - theme::BAR_H - 2.0 * theme::BAR_MARGIN;
    let y = ((h - side) / 2.0).min(bottom - height).max(0.0);
    AudioGeometry {
        bounds: Rect::new((w - width) / 2.0, y, width, height),
        cover: Rect::new((width - side) / 2.0, 0.0, side, side),
        title: Rect::new(0.0, title_y, width, title_h),
        details: details.then_some(Rect::new(0.0, title_y + title_h, width, details_h)),
        centered: true,
    }
}

/// Strip at the bottom of the window, in physical pixels, that subtitles must stay above while the
/// bar is `controls_t` shown: the bar, its margin and a small gap, scaled by the fade so the
/// subtitles move with it. `None` when the bar is gone.
pub fn subtitle_inset_px(controls_t: f32, scale: f32, pip: bool) -> Option<u32> {
    let logical = bar_height(pip) + bar_margin(pip) + theme::SUBTITLE_BAR_GAP;
    let px = (logical * controls_t.clamp(0.0, 1.0) * scale.max(1.0)).round();
    (px >= 1.0).then_some(px as u32)
}

/// Whether a control is a slider, a label or a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Button,
    Label,
    Slider,
}

pub fn shape_of(id: WidgetId) -> Shape {
    match id {
        WidgetId::Seek | WidgetId::Volume => Shape::Slider,
        WidgetId::Elapsed | WidgetId::Total => Shape::Label,
        _ => Shape::Button,
    }
}

/// Area that reacts to the pointer; sliders get a taller and wider target than their track.
pub fn hit_rect(id: WidgetId, r: Rect) -> Rect {
    if shape_of(id) == Shape::Slider {
        let (_, cy) = r.center();
        Rect::new(
            r.x - 6.0,
            cy - theme::SLIDER_HIT_H / 2.0,
            r.w + 12.0,
            theme::SLIDER_HIT_H,
        )
    } else {
        r
    }
}

/// Where the seek tooltip goes: its glass body, the picture inside and the lines of text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TooltipGeom {
    pub body: Rect,
    pub image: Option<Rect>,
    /// The chapter name, when there is one: above the time.
    pub chapter: Option<Rect>,
    pub time: Rect,
    /// Corner radius of the body.
    pub radius: f32,
}

/// Places the tooltip above the bar, centred on the pointer and kept inside the window (8 px from
/// each edge). The picture shrinks when the window is too short to hold it above the bar. With a
/// chapter name the text takes two lines: the name, then the time. `time_w` and `chapter_w` are the
/// widths of the two texts.
pub fn tooltip_geometry(
    anchor_x: f32,
    bar_y: f32,
    content_w: f32,
    time_w: f32,
    chapter_w: Option<f32>,
    aspect: f32,
    with_thumb: bool,
) -> TooltipGeom {
    let (pad, caption) = (theme::TOOLTIP_PAD, theme::TOOLTIP_CAPTION_H);
    let aspect = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        16.0 / 9.0
    };
    let text_block = if chapter_w.is_some() { 48.0 } else { caption };
    let th = (theme::TOOLTIP_THUMB_W / aspect)
        .min(theme::TOOLTIP_THUMB_MAX_H)
        .min((bar_y - theme::TOOLTIP_GAP - text_block - pad - 8.0).max(0.0));
    let tw = (th * aspect).min(theme::TOOLTIP_THUMB_W);
    let image = with_thumb && th > 1.0 && tw > 1.0;
    let time_w = time_w.ceil() + 32.0;
    let (w, h) = if image {
        (
            (tw + 2.0 * pad).max(time_w).min(theme::TOOLTIP_MAX_W),
            pad + th + text_block,
        )
    } else if let Some(ch_w) = chapter_w {
        (
            (ch_w.ceil() + 24.0)
                .max(time_w)
                .min(theme::TOOLTIP_CAPTION_MAX_W),
            50.0,
        )
    } else {
        (time_w.min(theme::TOOLTIP_CAPTION_MAX_W), caption)
    };
    let max_x = (content_w - w - 8.0).max(8.0);
    let x = (anchor_x - w / 2.0).clamp(8.0, max_x);
    let y = (bar_y - theme::TOOLTIP_GAP - h).max(0.0);
    let line = |y: f32| Rect::new(x + 12.0, y, (w - 24.0).max(0.0), 20.0);
    let (chapter, time) = match (image, chapter_w) {
        (true, Some(_)) => (
            Some(Rect::new(x + (w - tw) / 2.0, y + pad + th + 4.0, tw, 20.0)),
            line(y + pad + th + 24.0),
        ),
        (false, Some(_)) => (Some(line(y + 5.0)), line(y + 25.0)),
        (_, None) => (
            None,
            Rect::new(x + 12.0, y + h - caption, (w - 24.0).max(0.0), caption),
        ),
    };
    TooltipGeom {
        body: Rect::new(x, y, w, h),
        image: image.then(|| Rect::new(x + (w - tw) / 2.0, y + pad, tw, th)),
        chapter,
        time,
        radius: theme::TOOLTIP_RADIUS.min(h / 2.0),
    }
}

/// Maps an x coordinate to 0..1 along a slider track.
pub fn fraction_at(track: Rect, x: f32) -> f32 {
    if track.w <= 0.0 {
        0.0
    } else {
        ((x - track.x) / track.w).clamp(0.0, 1.0)
    }
}

/// Segments of a slider track split at chapter ticks, as `(start, end)` fractions. Ticks outside
/// (0, 1) and duplicates are ignored.
pub fn track_segments(ticks: &[f32]) -> Vec<(f32, f32)> {
    let mut cuts: Vec<f32> = ticks
        .iter()
        .copied()
        .filter(|t| *t > 0.001 && *t < 0.999)
        .collect();
    cuts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    cuts.dedup_by(|a, b| (*a - *b).abs() < 0.001);
    let mut out = Vec::with_capacity(cuts.len() + 1);
    let mut start = 0.0;
    for c in cuts {
        out.push((start, c));
        start = c;
    }
    out.push((start, 1.0));
    out
}

/// Width of the OSD pill for a text `text_w` wide in a window `client_w` wide.
pub fn osd_width(text_w: f32, client_w: f32) -> f32 {
    (text_w.ceil() + 2.0 * theme::OSD_PAD_X + 4.0)
        .min(theme::OSD_W)
        .min(client_w - 16.0)
        .max(1.0)
}

/// Ease-out with a short, damped return, for movement (never for opacity).
pub fn settle(progress: f32) -> f32 {
    let p = progress.clamp(0.0, 1.0);
    p + 1.55 * p.powi(3) * (1.0 - p)
}

#[cfg(test)]
mod tests;
