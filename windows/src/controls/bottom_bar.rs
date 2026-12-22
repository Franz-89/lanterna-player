//! The floating control bar: layout, model synchronisation and drawing.

use crate::draw::gfx::{Canvas, Result};
use crate::draw::icons::Icon;
use crate::draw::widgets::{Kind, Slider, Widget, WidgetId, track_segments};
use crate::panels::settings::preferences::AbLoop;
use crate::platform::util::{Rect, fmt_bar_time};
use crate::strings;
use crate::theme;
use lanterna_core::media::profile::BarSet;
use lanterna_core::{MediaProfile, VOLUME_MAX};

/// The local volume slider's 100% mark in its logical range.
const NORMAL_VOLUME: f32 = 100.0;
const NORMAL_FRACTION: f32 = NORMAL_VOLUME / VOLUME_MAX as f32;

pub(super) struct VolumeTrack {
    normal_end: f32,
    boost_start: f32,
}

impl VolumeTrack {
    pub fn new(width: f32) -> Self {
        // Keep both pieces proportional while the inline slider is opening.
        let gap = (theme::CHAPTER_GAP / width.max(theme::CHAPTER_GAP)).min(0.25);
        let normal_end = (1.0 - gap) * NORMAL_FRACTION;
        Self {
            normal_end,
            boost_start: normal_end + gap,
        }
    }

    fn knob(&self, value: f32) -> f32 {
        if value < NORMAL_FRACTION {
            self.normal_end * value / NORMAL_FRACTION
        } else if value > NORMAL_FRACTION {
            self.boost_start
                + (1.0 - self.boost_start) * (value - NORMAL_FRACTION) / (1.0 - NORMAL_FRACTION)
        } else {
            (self.normal_end + self.boost_start) / 2.0
        }
    }

    pub fn volume(&self, fraction: f32, dragging: bool) -> f64 {
        let v = if fraction < self.normal_end {
            NORMAL_VOLUME * (fraction / self.normal_end)
        } else if fraction > self.boost_start {
            NORMAL_VOLUME
                + (VOLUME_MAX as f32 - NORMAL_VOLUME)
                    * ((fraction - self.boost_start) / (1.0 - self.boost_start))
        } else {
            NORMAL_VOLUME
        };
        if dragging && (v - NORMAL_VOLUME).abs() <= 3.0 {
            f64::from(NORMAL_VOLUME)
        } else {
            f64::from(v.round())
        }
    }

    /// Returns the split notch rectangle when the knob overlaps the 100% gap so the boost
    /// boundary stays visible without altering the hit target.
    pub fn split_notch(&self, track: Rect, played_x: f32, cy: f32, knob_r: f32) -> Option<Rect> {
        let gap_x0 = track.x + track.w * self.normal_end;
        let gap_x1 = track.x + track.w * self.boost_start;
        (gap_x1 > gap_x0 && played_x + knob_r > gap_x0 && played_x - knob_r < gap_x1).then_some(
            Rect::new(gap_x0, cy - knob_r, gap_x1 - gap_x0, knob_r * 2.0),
        )
    }
}

/// What the bar shows; built by the app from the playback state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BarView {
    pub has_media: bool,
    /// What the kind of the open file allows.
    pub profile: MediaProfile,
    pub position: f64,
    pub duration: f64,
    pub buffered: f64,
    pub paused: bool,
    pub ended: bool,
    pub volume: f64,
    pub muted: bool,
    pub has_previous: bool,
    pub has_next: bool,
    pub has_subtitles: bool,
    pub subtitles_on: bool,
    pub is_360: bool,
    pub loading: bool,
    /// True when the loaded image is zoomed past Fit (clicking Zoom returns to Fit).
    pub image_zoomed: bool,
    /// True when the slideshow is currently running.
    pub slideshow: bool,
    /// True when the playlist has more than one entry and can start a slideshow.
    pub can_slideshow: bool,
    /// The picture has a motion clip to play: the motion button is shown.
    pub can_motion: bool,
    /// The clip is playing.
    pub motion: bool,
    pub gear_open: bool,
    /// A 3D model is open and drawn in wireframe.
    pub model_wireframe: bool,
    /// A 3D model is open and turns by itself.
    pub model_turntable: bool,
    /// The information panel of the picture is open.
    pub image_info_open: bool,
    /// A TV is known: the cast button is shown.
    pub cast_available: bool,
    /// The window is a remote control for a TV.
    pub casting: bool,
    pub fullscreen: bool,
    pub show_remaining: bool,
    /// Chapter start times in seconds.
    pub chapters: Vec<f64>,
    pub ab_loop: AbLoop,
}

/// Which set of controls the bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BarMode {
    /// The full transport bar (`BarSet::Timeline`).
    #[default]
    Timeline,
    /// Picture-in-Picture: restore, play/pause and close only.
    Pip,
    /// Single row of controls to the right of the cover in the compact window (`BarSet::Compact`).
    Compact,
    /// Floating picture controls: navigation, optional animation playback/timeline, zoom, rotate,
    /// slideshow, settings and fullscreen (`BarSet::Picture`).
    Picture,
    /// Floating 3D model controls: navigation, reset view, turntable, wireframe and fullscreen
    /// (`BarSet::Model`).
    Model,
}

impl BarMode {
    /// The bar the profile of the open file asks for. `framed` is true while the compact window is at its compact
    /// size: in fullscreen or while it is being sized the compact set shows the full transport bar.
    pub fn of(set: BarSet, framed: bool) -> Self {
        match set.shown(framed) {
            BarSet::Timeline => BarMode::Timeline,
            BarSet::Compact => BarMode::Compact,
            BarSet::Picture => BarMode::Picture,
            BarSet::Model => BarMode::Model,
        }
    }

    pub fn height(self) -> f32 {
        match self {
            BarMode::Timeline | BarMode::Picture | BarMode::Model => theme::BAR_H,
            BarMode::Pip => theme::PIP_BAR_H,
            BarMode::Compact => theme::AUDIO_BAR_H,
        }
    }

    pub fn margin(self) -> f32 {
        match self {
            BarMode::Timeline | BarMode::Picture | BarMode::Model => theme::BAR_MARGIN,
            BarMode::Pip => theme::PIP_BAR_MARGIN,
            BarMode::Compact => theme::AUDIO_PAD,
        }
    }
}

/// Inputs to the responsive single-row bar layout.
#[derive(Debug, Clone, Copy)]
pub struct LayoutParams {
    pub width: f32,
    pub mode: BarMode,
    pub pip_allowed: bool,
    pub cast: bool,
    /// Image bar: the motion button takes part in the layout.
    pub motion: bool,
    pub play_pause: bool,
    pub timeline: bool,
    pub volume_expand_t: f32,
    pub elapsed_w: f32,
    pub total_w: f32,
}

impl Default for LayoutParams {
    fn default() -> Self {
        Self {
            width: theme::BAR_MAX_W,
            mode: BarMode::Timeline,
            pip_allowed: true,
            cast: false,
            motion: false,
            play_pause: true,
            timeline: true,
            volume_expand_t: 0.0,
            elapsed_w: 48.0,
            total_w: 56.0,
        }
    }
}

/// Panel-local rectangles for a bar `width` dip wide, without optional flags tuned for tests.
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

/// Computes panel-local widget rectangles for `p`.
#[cfg(test)]
pub fn compute_layout_params(p: &LayoutParams) -> Vec<(WidgetId, Rect)> {
    compute_layout_with_width(p).1
}

/// Computes `(bar_width, widget_rects)` for `p`. Without a timeline in [`BarMode::Picture`], the
/// returned bar width is shrunk to its visible content so the compositor centres it.
pub fn compute_layout_with_width(p: &LayoutParams) -> (f32, Vec<(WidgetId, Rect)>) {
    use theme::*;
    if p.mode == BarMode::Picture {
        return compute_image_layout(p);
    }
    if p.mode == BarMode::Model {
        return compute_model_layout(p);
    }
    let cy = p.mode.height() / 2.0;
    if p.mode == BarMode::Pip {
        let btn = |x: f32, w: f32, h: f32| Rect::new(x, cy - h / 2.0, w, h);
        return (
            p.width,
            vec![
                (WidgetId::Restore, btn(6.0, BUTTON_SIZE, BUTTON_SIZE)),
                (
                    WidgetId::PlayPause,
                    btn((p.width - PLAY_SIZE) / 2.0, PLAY_SIZE, PLAY_SIZE),
                ),
                (
                    WidgetId::Close,
                    btn(p.width - 6.0 - BUTTON_SIZE, BUTTON_SIZE, BUTTON_SIZE),
                ),
            ],
        );
    }

    let is_audio = p.mode == BarMode::Compact;
    let pad = if is_audio { 6.0 } else { BAR_PAD };
    let btn_s = if is_audio { 32.0 } else { BUTTON_SIZE };
    let play_s = if is_audio { 36.0 } else { PLAY_SIZE };
    let btn_gap = BAR_BUTTON_GAP;
    let group_gap = if is_audio { 4.0 } else { 8.0 };
    let vol_max = if is_audio { 48.0 } else { BAR_VOLUME_W };
    let vol_gap = 4.0;
    let seek_min = SEEK_MIN_W;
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
            pad + left_w + seek_gap + seek_min + after_seek
        };

    // Reserve the expanded volume slider so hovering the speaker never shifts or drops controls.
    let fits = |skip: bool, elapsed: bool, total: bool, pip: bool, cast: bool| -> bool {
        required(skip, elapsed, total, pip, cast, vol_max) <= p.width + 0.01
    };

    // Narrow hiding order: PiP, Cast, total time, Previous/Next (together), elapsed time.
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
    (p.width, out)
}

/// Which optional parts of the image bar are shown.
#[derive(Clone, Copy)]
struct ImageShown {
    skip: bool,
    elapsed: bool,
    total: bool,
    zoom: bool,
    rotate: bool,
    info: bool,
    motion: bool,
}

fn compute_image_layout(p: &LayoutParams) -> (f32, Vec<(WidgetId, Rect)>) {
    use theme::*;
    let cy = p.mode.height() / 2.0;
    let pad = BAR_PAD;
    let btn_s = BUTTON_SIZE;
    let play_s = PLAY_SIZE;
    let btn_gap = BAR_BUTTON_GAP;
    let group_gap = 8.0;
    let seek_min = SEEK_MIN_W;
    let seek_gap = pad + BAR_KNOB_HOVER_R;
    let elapsed_w = p.elapsed_w.max(36.0);
    let total_w = p.total_w.max(40.0);

    let mut shown = ImageShown {
        skip: true,
        elapsed: p.timeline,
        total: p.timeline,
        zoom: true,
        rotate: true,
        info: true,
        motion: p.motion,
    };

    let left_width = |skip: bool| -> f32 {
        let mut w = 0.0;
        let mut count = 0;
        if skip {
            w += btn_s + btn_gap + btn_s;
            count += 2;
        }
        if p.play_pause {
            if count > 0 {
                w += btn_gap;
            }
            w += play_s;
        }
        w
    };

    let right_width = |s: ImageShown| -> f32 {
        let count = 3
            + usize::from(s.zoom)
            + usize::from(s.rotate)
            + usize::from(s.info)
            + usize::from(s.motion);
        count as f32 * btn_s + (count - 1) as f32 * btn_gap
    };

    let required = |s: ImageShown| -> f32 {
        let lw = left_width(s.skip);
        let rw = right_width(s);
        if p.timeline {
            let before_seek = lw
                + if s.elapsed {
                    (if lw > 0.0 { group_gap } else { 0.0 }) + elapsed_w
                } else {
                    0.0
                };
            let after_seek = if s.total {
                seek_gap + total_w + group_gap + rw + pad
            } else {
                seek_gap + rw + pad
            };
            pad + before_seek
                + if before_seek > 0.0 {
                    seek_gap
                } else {
                    BAR_KNOB_HOVER_R
                }
                + seek_min
                + after_seek
        } else {
            let mid_gap = if lw > 0.0 { group_gap } else { 0.0 };
            pad + lw + mid_gap + rw + pad
        }
    };

    let fits = |s: ImageShown| -> bool { required(s) <= p.width + 0.01 };

    // Narrow hiding order: Total, Elapsed, Info, Motion, Rotate, Zoom, Previous/Next (together).
    if shown.total && !fits(shown) {
        shown.total = false;
    }
    if shown.elapsed && !fits(shown) {
        shown.elapsed = false;
    }
    if shown.info && !fits(shown) {
        shown.info = false;
    }
    if shown.motion && !fits(shown) {
        shown.motion = false;
    }
    if shown.rotate && !fits(shown) {
        shown.rotate = false;
    }
    if shown.zoom && !fits(shown) {
        shown.zoom = false;
    }
    if shown.skip && !fits(shown) {
        shown.skip = false;
    }

    let bar_w = if p.timeline {
        p.width
    } else {
        required(shown).min(p.width)
    };

    let box_at = |x: f32, side: f32| Rect::new(x, cy - side / 2.0, side, side);
    let mut out = Vec::new();
    let mut x = pad;
    let mut left_any = false;
    if shown.skip {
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

    // The right-hand buttons, left to right, from `start`.
    let right_buttons = |start: f32, out: &mut Vec<(WidgetId, Rect)>| {
        let ids = [
            (shown.zoom, WidgetId::Zoom),
            (shown.rotate, WidgetId::Rotate),
            (shown.motion, WidgetId::Motion),
            (true, WidgetId::Slideshow),
            (shown.info, WidgetId::Info),
            (true, WidgetId::Settings),
            (true, WidgetId::Fullscreen),
        ];
        let mut at = start;
        for (_, id) in ids.into_iter().filter(|(on, _)| *on) {
            out.push((id, box_at(at, btn_s)));
            at += btn_s + btn_gap;
        }
    };

    if p.timeline {
        if shown.elapsed {
            if left_any {
                x += group_gap;
            }
            out.push((WidgetId::Elapsed, Rect::new(x, cy - 16.0, elapsed_w, 32.0)));
            x += elapsed_w;
            left_any = true;
        }
        let seek_x = x + if left_any { seek_gap } else { BAR_KNOB_HOVER_R };
        let rw = right_width(shown);
        let mut rx = bar_w - pad;
        right_buttons(rx - rw, &mut out);
        rx -= rw + if shown.total { group_gap } else { seek_gap };
        if shown.total {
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
        right_buttons(x, &mut out);
    }
    (bar_w, out)
}

/// The model bar: Previous, Next, then Reset view, Turntable, Wireframe and Fullscreen, as wide
/// as its content. When it is narrow Wireframe goes first, then Turntable, then Reset view, then
/// Previous and Next together; Fullscreen stays.
fn compute_model_layout(p: &LayoutParams) -> (f32, Vec<(WidgetId, Rect)>) {
    use theme::*;
    let cy = p.mode.height() / 2.0;
    let (pad, side, gap, group_gap) = (BAR_PAD, BUTTON_SIZE, BAR_BUTTON_GAP, 8.0);
    // The groups, left to right, with the id of each button; `hide` is the order they go in.
    let mut shown = [true; 5]; // skip pair, reset, turntable, wireframe, info
    let width_of = |shown: &[bool; 5]| -> f32 {
        let mut buttons = 1; // Fullscreen
        let mut groups = 0;
        if shown[0] {
            buttons += 2;
            groups += 1;
        }
        buttons += usize::from(shown[1])
            + usize::from(shown[2])
            + usize::from(shown[3])
            + usize::from(shown[4]);
        groups += usize::from(shown[1] || shown[2] || shown[3]);
        // The last group is Fullscreen, set apart like the picture bar's.
        let gaps = (buttons - 1) as f32 * gap;
        let _ = groups;
        pad * 2.0 + buttons as f32 * side + gaps
    };
    for hide in [4, 3, 2, 1, 0] {
        if width_of(&shown) <= p.width + 0.01 {
            break;
        }
        shown[hide] = false;
    }
    let bar_w = width_of(&shown).min(p.width);
    let box_at = |x: f32| Rect::new(x, cy - side / 2.0, side, side);
    let mut out = Vec::new();
    let mut x = pad;
    let mut put = |id: WidgetId, x: &mut f32| {
        out.push((id, box_at(*x)));
        *x += side + gap;
    };
    if shown[0] {
        put(WidgetId::Previous, &mut x);
        put(WidgetId::Next, &mut x);
    }
    if shown[1] {
        put(WidgetId::ResetView, &mut x);
    }
    if shown[2] {
        put(WidgetId::Turntable, &mut x);
    }
    if shown[3] {
        put(WidgetId::Wireframe, &mut x);
    }
    if shown[4] {
        put(WidgetId::Info, &mut x);
    }
    put(WidgetId::Fullscreen, &mut x);
    let _ = group_gap;
    (bar_w, out)
}

/// Width of the bar in dip for a client area `client_w` dip wide.
pub fn bar_width(client_w: f32, mode: BarMode) -> f32 {
    let max = if mode == BarMode::Pip {
        theme::PIP_BAR_MAX_W
    } else {
        theme::BAR_MAX_W
    };
    (client_w - 2.0 * mode.margin()).clamp(0.0, max)
}

pub struct BottomBar {
    pub widgets: Vec<Widget>,
    pub width: f32,
    max_width: f32,
    pub mode: BarMode,
    pip_allowed: bool,
    /// The cast button takes part in the layout.
    cast: bool,
    /// The motion button takes part in the image bar layout.
    motion: bool,
    play_pause: bool,
    timeline: bool,
    volume_expand_t: f32,
    elapsed_w: f32,
    total_w: f32,
}

fn slider(track_h: f32, hover_h: f32) -> Kind {
    Kind::Slider(Slider {
        value: 0.0,
        buffered: 0.0,
        loop_points: None,
        ticks: Vec::new(),
        track_h,
        track_hover_h: hover_h,
    })
}

fn estimate_text_width(text: &str) -> f32 {
    text.chars()
        .map(|c| if c.len_utf8() >= 3 { 13.0 } else { 7.4 })
        .sum()
}

impl BottomBar {
    pub fn new() -> BottomBar {
        let icon = |ic: Icon, size: f32| Kind::IconButton { icon: ic, size };
        let label = |right_aligned: bool| Kind::Label {
            text: String::new(),
            right_aligned,
        };
        let widgets = vec![
            Widget::new(
                WidgetId::Previous,
                icon(Icon::SkipPrevious, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::PlayPause,
                icon(Icon::PlayArrow, theme::BAR_ICON_SIZE),
            ),
            Widget::new(WidgetId::Next, icon(Icon::SkipNext, theme::PANEL_ICON_SIZE)),
            Widget::new(WidgetId::Mute, icon(Icon::VolumeUp, theme::PANEL_ICON_SIZE)),
            Widget::new(
                WidgetId::Volume,
                slider(theme::VOLUME_TRACK_H, theme::VOLUME_TRACK_H + 2.0),
            ),
            Widget {
                clickable: true,
                ..Widget::new(WidgetId::Elapsed, label(true))
            },
            Widget::new(
                WidgetId::Seek,
                slider(theme::SEEK_TRACK_H, theme::SEEK_TRACK_HOVER_H),
            ),
            Widget {
                clickable: true,
                ..Widget::new(WidgetId::Total, label(false))
            },
            Widget::new(
                WidgetId::Subtitles,
                icon(Icon::ClosedCaption, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::Zoom, icon(Icon::ZoomIn, theme::PANEL_ICON_SIZE)),
            Widget::new(
                WidgetId::Rotate,
                icon(Icon::RotateRight, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Motion,
                icon(Icon::MotionPhotosOn, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Slideshow,
                icon(Icon::Slideshow, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::Info, icon(Icon::Info, theme::PANEL_ICON_SIZE)),
            Widget::new(
                WidgetId::Settings,
                icon(Icon::Settings, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Pip,
                icon(Icon::PictureInPictureAlt, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::Cast, icon(Icon::Cast, theme::PANEL_ICON_SIZE)),
            Widget::new(
                WidgetId::Fullscreen,
                icon(Icon::Fullscreen, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::ResetView,
                icon(Icon::CenterFocusStrong, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Turntable,
                icon(Icon::Rotation3d, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Wireframe,
                icon(Icon::DeployedCode, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Restore,
                icon(Icon::FullscreenExit, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::Close, icon(Icon::Close, theme::PANEL_ICON_SIZE)),
        ];
        let mut bar = BottomBar {
            widgets,
            width: 0.0,
            max_width: 0.0,
            mode: BarMode::Timeline,
            pip_allowed: true,
            cast: false,
            motion: false,
            play_pause: true,
            timeline: true,
            volume_expand_t: 0.0,
            elapsed_w: 48.0,
            total_w: 56.0,
        };
        bar.set_width(theme::BAR_MAX_W);
        bar
    }

    pub fn set_mode(&mut self, mode: BarMode) {
        self.mode = mode;
    }

    pub fn widget(&self, id: WidgetId) -> Option<&Widget> {
        self.widgets.iter().find(|w| w.id == id)
    }

    pub fn widget_mut(&mut self, id: WidgetId) -> Option<&mut Widget> {
        self.widgets.iter_mut().find(|w| w.id == id)
    }

    pub fn volume_expand_t(&self) -> f32 {
        self.volume_expand_t
    }

    pub fn set_volume_expand(&mut self, t: f32) -> bool {
        let t = t.clamp(0.0, 1.0);
        let endpoint = (t == 0.0 || t == 1.0) && self.volume_expand_t != t;
        if !endpoint && (self.volume_expand_t - t).abs() < 1e-4 {
            return false;
        }
        self.volume_expand_t = t;
        self.relayout();
        true
    }

    /// Re-lays out the widgets for an available bar width `width` dip.
    pub fn set_width(&mut self, width: f32) {
        self.max_width = width;
        self.relayout();
    }

    fn relayout(&mut self) {
        let (bar_w, layout) = compute_layout_with_width(&LayoutParams {
            width: self.max_width,
            mode: self.mode,
            pip_allowed: self.pip_allowed,
            cast: self.cast,
            motion: self.motion,
            play_pause: self.play_pause,
            timeline: self.timeline,
            volume_expand_t: self.volume_expand_t,
            elapsed_w: self.elapsed_w,
            total_w: self.total_w,
        });
        self.width = bar_w;
        for w in &mut self.widgets {
            match layout.iter().find(|(id, _)| *id == w.id) {
                Some((_, r)) => {
                    w.rect = *r;
                    w.visible = true;
                }
                None => w.visible = false,
            }
        }
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<WidgetId> {
        if let Some(w) = self
            .widgets
            .iter()
            .find(|w| w.visible && w.rect.contains(x, y))
        {
            return w.is_interactive().then_some(w.id);
        }
        self.widgets
            .iter()
            .rev()
            .find(|w| w.is_interactive() && Self::widget_hit_rect(w).contains(x, y))
            .map(|w| w.id)
    }

    /// Disabled visible button under `(x, y)` (for informational tooltips without click/hover).
    pub fn disabled_hit(&self, x: f32, y: f32) -> Option<WidgetId> {
        self.widgets
            .iter()
            .rev()
            .find(|w| w.visible && !w.enabled && Self::widget_hit_rect(w).contains(x, y))
            .map(|w| w.id)
    }

    fn widget_hit_rect(w: &Widget) -> Rect {
        w.hit_rect(theme::SLIDER_HIT_H)
    }

    /// True when the pointer sits on the speaker button, the expanded slider, or the 4 dip gap
    /// between them while the volume slider is open.
    pub fn is_in_volume_zone(&self, x: f32, y: f32) -> bool {
        let Some(mute) = self.widget(WidgetId::Mute).filter(|w| w.visible) else {
            return false;
        };
        if mute.rect.contains(x, y) {
            return true;
        }
        if self.volume_expand_t <= 0.0 {
            return false;
        }
        let Some(vol) = self.widget(WidgetId::Volume).filter(|w| w.visible) else {
            return false;
        };
        let hr = Self::widget_hit_rect(vol);
        let bridge = Rect::new(
            mute.rect.right(),
            mute.rect.y.min(hr.y),
            (hr.right() - mute.rect.right()).max(0.0),
            mute.rect.h.max(hr.h),
        );
        hr.contains(x, y) || bridge.contains(x, y)
    }

    /// Ids of the widgets Tab can reach, in visual order.
    pub fn focus_order(&self) -> Vec<WidgetId> {
        let mut items: Vec<&Widget> = self.widgets.iter().filter(|w| w.is_interactive()).collect();
        items.sort_by(|a, b| {
            a.rect
                .x
                .partial_cmp(&b.rect.x)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        items.into_iter().map(|w| w.id).collect()
    }

    /// Returns `id` if it is currently interactive, otherwise the nearest interactive widget in the
    /// bar's canonical visual order (preferring the preceding neighbour on a tie).
    pub fn nearest_interactive(&self, id: WidgetId) -> Option<WidgetId> {
        if self.widget(id).is_some_and(Widget::is_interactive) {
            return Some(id);
        }
        let origin_idx = self.widgets.iter().position(|w| w.id == id)?;
        self.widgets
            .iter()
            .enumerate()
            .filter(|(_, w)| w.is_interactive())
            .min_by_key(|&(i, _)| (i.abs_diff(origin_idx), usize::from(i > origin_idx)))
            .map(|(_, w)| w.id)
    }

    /// Visible bar widgets in visual reading order, always including Volume after Mute so
    /// screen readers can reach the volume slider even while it is collapsed.
    pub fn a11y_order(&self) -> Vec<WidgetId> {
        let mut items: Vec<&Widget> = self.widgets.iter().filter(|w| w.visible).collect();
        items.sort_by(|a, b| {
            a.rect
                .x
                .partial_cmp(&b.rect.x)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut out = Vec::with_capacity(items.len() + 1);
        let mut has_volume = items.iter().any(|w| w.id == WidgetId::Volume);
        for w in items {
            out.push(w.id);
            if w.id == WidgetId::Mute && !has_volume {
                out.push(WidgetId::Volume);
                has_volume = true;
            }
        }
        out
    }

    /// Copies the playback view into the widgets. Returns true when anything visible changed.
    #[cfg(test)]
    pub fn apply_view(&mut self, v: &BarView) -> bool {
        self.apply_view_with_widths(v, None, None)
    }

    pub fn apply_view_with_widths(
        &mut self,
        v: &BarView,
        measured_elapsed_w: Option<f32>,
        measured_total_w: Option<f32>,
    ) -> bool {
        // Whether a widget changed, found widget by widget while applying: a copy of every widget
        // (with its labels and tick lists) per state tick would cost more than it tells.
        let changed = std::cell::Cell::new(false);
        let dur = v.duration.max(0.0);
        let zeros = if dur > 0.0 {
            fmt_bar_time(dur)
                .chars()
                .map(|c| if c.is_ascii_digit() { '0' } else { c })
                .collect::<String>()
        } else {
            "0:00".to_string()
        };
        let next_elapsed_w =
            measured_elapsed_w.unwrap_or_else(|| estimate_text_width(&zeros) + theme::BAR_TIME_PAD);
        let next_total_w = measured_total_w.unwrap_or_else(|| {
            let probe = if dur > 0.0 {
                strings::text_with(strings::Key::RemainingTime, &[("time", &zeros)])
            } else {
                "0:00".to_string()
            };
            estimate_text_width(&probe) + theme::BAR_TIME_PAD
        });
        let pip_allowed = v.profile.pip;
        let play_pause = v.profile.play_pause;
        let timeline = v.profile.timeline;
        if self.cast != v.cast_available
            || self.motion != v.can_motion
            || self.pip_allowed != pip_allowed
            || self.play_pause != play_pause
            || self.timeline != timeline
            || (self.elapsed_w - next_elapsed_w).abs() > 0.5
            || (self.total_w - next_total_w).abs() > 0.5
        {
            self.cast = v.cast_available;
            self.motion = v.can_motion;
            self.pip_allowed = pip_allowed;
            self.play_pause = play_pause;
            self.timeline = timeline;
            self.elapsed_w = next_elapsed_w;
            self.total_w = next_total_w;
            self.relayout();
            changed.set(true);
        }
        let frac = |t: f64| {
            if dur > 0.0 {
                (t / dur).clamp(0.0, 1.0) as f32
            } else {
                0.0
            }
        };
        let set = |bar: &mut BottomBar, id: WidgetId, f: &dyn Fn(&mut Widget)| {
            if let Some(w) = bar.widget_mut(id) {
                let old = w.clone();
                f(w);
                if *w != old {
                    changed.set(true);
                }
            }
        };
        let play_icon_s = if self.mode == BarMode::Compact {
            20.0
        } else {
            theme::BAR_ICON_SIZE
        };
        let icon_s = if self.mode == BarMode::Compact {
            18.0
        } else {
            theme::PANEL_ICON_SIZE
        };
        set(self, WidgetId::Previous, &|w| {
            w.enabled = v.has_previous;
            w.kind = Kind::IconButton {
                icon: Icon::SkipPrevious,
                size: icon_s,
            };
        });
        set(self, WidgetId::PlayPause, &|w| {
            w.enabled = v.has_media;
            w.kind = Kind::IconButton {
                icon: if v.has_media && v.ended {
                    Icon::Replay
                } else if !v.has_media || v.paused {
                    Icon::PlayArrow
                } else {
                    Icon::Pause
                },
                size: play_icon_s,
            };
        });
        set(self, WidgetId::Next, &|w| {
            w.enabled = v.has_next;
            w.kind = Kind::IconButton {
                icon: Icon::SkipNext,
                size: icon_s,
            };
        });
        let clickable_time = v.has_media && dur > 0.0;
        // The labels and the seek slider own heap data: they are compared with what is shown
        // before anything is written, so an unchanged tick copies and allocates nothing for them.
        let set_label = |bar: &mut BottomBar, id: WidgetId, text: String| {
            if let Some(w) = bar.widget_mut(id) {
                let same = w.enabled == v.has_media
                    && w.clickable == clickable_time
                    && matches!(&w.kind, Kind::Label { text: shown, right_aligned: false } if *shown == text);
                if !same {
                    w.enabled = v.has_media;
                    w.clickable = clickable_time;
                    w.kind = Kind::Label {
                        text,
                        right_aligned: false,
                    };
                    changed.set(true);
                }
            }
        };
        set_label(self, WidgetId::Elapsed, fmt_bar_time(v.position));
        let total_text = if v.show_remaining && dur > 0.0 {
            strings::remaining_time(dur - v.position)
        } else {
            fmt_bar_time(dur)
        };
        set_label(self, WidgetId::Total, total_text);
        if let Some(w) = self.widget_mut(WidgetId::Seek) {
            let enabled = v.has_media && dur > 0.0;
            if w.enabled != enabled {
                w.enabled = enabled;
                changed.set(true);
            }
            // time-pos arrives many times a second: move the knob and the buffered fill only by a
            // visible amount (a quarter dip, under half a pixel up to 200% scale), so an unchanged
            // picture costs no redraw. Matters in the audio window, where the bar never hides.
            let min_step = 0.25 / w.rect.w.max(1.0);
            if let Some(s) = w.slider_mut() {
                let (value, buffered) = (frac(v.position), frac(v.buffered));
                if (value - s.value).abs() >= min_step || value == 0.0 || value == 1.0 {
                    changed.set(changed.get() || s.value != value);
                    s.value = value;
                }
                if (buffered - s.buffered).abs() >= min_step || buffered <= s.value {
                    let next = buffered.max(s.value);
                    changed.set(changed.get() || s.buffered != next);
                    s.buffered = next;
                }
                let same_ticks = s.ticks.len() == v.chapters.len()
                    && s.ticks.iter().zip(&v.chapters).all(|(t, c)| *t == frac(*c));
                if !same_ticks {
                    s.ticks = v.chapters.iter().map(|c| frac(*c)).collect();
                    changed.set(true);
                }
                let loop_points = match v.ab_loop {
                    AbLoop::Off => None,
                    AbLoop::Point(a) => Some((frac(a), None)),
                    AbLoop::Range(a, b) => Some((frac(a), Some(frac(b)))),
                };
                if s.loop_points != loop_points {
                    s.loop_points = loop_points;
                    changed.set(true);
                }
            }
        }
        let silent = v.muted || v.volume <= 0.5;
        set(self, WidgetId::Mute, &|w| {
            let ic = if silent {
                Icon::VolumeOff
            } else if v.volume < 50.0 {
                Icon::VolumeDown
            } else {
                Icon::VolumeUp
            };
            w.kind = Kind::IconButton {
                icon: ic,
                size: icon_s,
            };
        });
        if let Some(w) = self.widget_mut(WidgetId::Volume)
            && let Some(s) = w.slider_mut()
        {
            let max = if v.casting {
                f64::from(NORMAL_VOLUME)
            } else {
                VOLUME_MAX
            };
            let value = if v.muted {
                0.0
            } else {
                (v.volume / max).clamp(0.0, 1.0) as f32
            };
            let marks: &[f32] = if v.casting { &[] } else { &[NORMAL_FRACTION] };
            if s.value != value || s.ticks != marks {
                s.value = value;
                s.ticks.clear();
                s.ticks.extend_from_slice(marks);
                changed.set(true);
            }
        }
        set(self, WidgetId::Subtitles, &|w| {
            w.enabled = v.has_media && v.has_subtitles;
            w.active = v.has_subtitles && v.subtitles_on;
            w.kind = Kind::IconButton {
                icon: if v.has_subtitles {
                    Icon::ClosedCaption
                } else {
                    Icon::ClosedCaptionDisabled
                },
                size: icon_s,
            };
        });
        set(self, WidgetId::Zoom, &|w| {
            w.enabled = v.has_media && v.profile.zoom_pan && !v.is_360;
            w.active = v.image_zoomed;
            w.kind = Kind::IconButton {
                icon: if v.image_zoomed {
                    Icon::ZoomOut
                } else {
                    Icon::ZoomIn
                },
                size: icon_s,
            };
        });
        set(self, WidgetId::Rotate, &|w| {
            w.enabled = v.has_media && v.profile.rotate && !v.is_360 && !v.loading;
            w.kind = Kind::IconButton {
                icon: Icon::RotateRight,
                size: icon_s,
            };
        });
        set(self, WidgetId::Motion, &|w| {
            w.enabled = v.has_media && v.can_motion;
            w.active = v.motion;
            w.kind = Kind::IconButton {
                icon: Icon::MotionPhotosOn,
                size: icon_s,
            };
        });
        set(self, WidgetId::Slideshow, &|w| {
            w.enabled = v.has_media && v.profile.slideshow && (v.slideshow || v.can_slideshow);
            w.active = v.slideshow;
            w.kind = Kind::IconButton {
                icon: Icon::Slideshow,
                size: icon_s,
            };
        });
        set(self, WidgetId::Info, &|w| {
            w.enabled = v.has_media && v.profile.info;
            w.active = v.image_info_open;
            w.kind = Kind::IconButton {
                icon: Icon::Info,
                size: icon_s,
            };
        });
        set(self, WidgetId::ResetView, &|w| w.enabled = v.has_media);
        set(self, WidgetId::Turntable, &|w| {
            w.enabled = v.has_media;
            w.active = v.model_turntable;
        });
        set(self, WidgetId::Wireframe, &|w| {
            w.enabled = v.has_media;
            w.active = v.model_wireframe;
        });
        set(self, WidgetId::Settings, &|w| {
            w.enabled = v.has_media;
            w.active = v.gear_open;
        });
        set(self, WidgetId::Pip, &|w| {
            w.enabled = v.has_media && v.profile.pip;
        });
        set(self, WidgetId::Cast, &|w| {
            w.active = v.casting;
            w.kind = Kind::IconButton {
                icon: if v.casting {
                    Icon::CastConnected
                } else {
                    Icon::Cast
                },
                size: icon_s,
            };
        });
        set(self, WidgetId::Fullscreen, &|w| {
            w.kind = Kind::IconButton {
                icon: if v.fullscreen {
                    Icon::FullscreenExit
                } else {
                    Icon::Fullscreen
                },
                size: icon_s,
            };
        });
        changed.get()
    }

    pub fn draw(&self, c: &Canvas) -> Result<()> {
        for w in self.widgets.iter().filter(|w| w.visible) {
            draw_widget(c, w)?;
        }
        Ok(())
    }
}

/// Additional light above the base surface, faded by the compositor. The
/// slider overlay contains its larger track and thumb at their final size.
pub fn hover_bounds(w: &Widget) -> Rect {
    if matches!(w.kind, Kind::Slider(_)) {
        w.rect.inflate(10.0, 10.0)
    } else {
        w.rect
    }
}

pub fn draw_hover(c: &Canvas, w: &Widget) {
    let area = hover_bounds(w);
    let r = Rect::new(0.0, 0.0, area.w, area.h);
    if let Kind::Slider(s) = &w.kind {
        draw_slider(c, r.inflate(-10.0, -10.0), w.id, s, true, true);
    } else {
        c.fill_rrect(r, r.h / 2.0, theme::HOVER_BG);
        c.stroke_rrect(r, r.h / 2.0, c.hairline(), theme::BUTTON_BORDER);
    }
}

/// Draws one widget; shared with the empty-state button.
pub fn draw_widget(c: &Canvas, w: &Widget) -> Result<()> {
    let r = w.rect;
    let radius = r.h / 2.0;
    match &w.kind {
        Kind::IconButton { icon, size } => {
            if w.pressed && w.enabled {
                c.fill_rrect(r.inflate(-1.0, -1.0), radius - 1.0, theme::PRESSED_BG);
            }
            let color = if !w.enabled {
                theme::ICON_DISABLED
            } else if matches!(
                w.id,
                WidgetId::Cast
                    | WidgetId::Slideshow
                    | WidgetId::Info
                    | WidgetId::Motion
                    | WidgetId::Turntable
                    | WidgetId::Wireframe
            ) && w.active
            {
                theme::WARM
            } else {
                theme::ICON
            };
            let angle = if w.id == WidgetId::Settings && w.active {
                30.0_f32.to_radians()
            } else {
                0.0
            };
            c.icon_rotated(*icon, r, *size, color, angle)?;
            if matches!(
                w.id,
                WidgetId::Subtitles
                    | WidgetId::Slideshow
                    | WidgetId::Info
                    | WidgetId::Motion
                    | WidgetId::Turntable
                    | WidgetId::Wireframe
            ) && w.active
            {
                let (cx, cy) = r.center();
                c.fill_rrect(
                    Rect::new(
                        cx - theme::CC_UNDERLINE_W / 2.0,
                        cy + theme::CC_UNDERLINE_OFFSET,
                        theme::CC_UNDERLINE_W,
                        theme::CC_UNDERLINE_H,
                    ),
                    theme::CC_UNDERLINE_H / 2.0,
                    theme::WARM,
                );
            }
        }
        Kind::TextButton { label } => {
            lanterna_kit::controls::draw_honey_face(c, r, false, w.pressed)?;
            let label_w = c.fonts.measure(label, &c.fonts.button);
            let x = r.center().0 - (label_w + 26.0) / 2.0;
            c.icon(
                Icon::Folder,
                Rect::new(x, r.y, 18.0, r.h),
                theme::PANEL_ICON_SIZE,
                theme::INK,
            )?;
            c.text(
                label,
                Rect::new(x + 24.0, r.y, label_w + 4.0, r.h),
                &c.fonts.button,
                theme::INK,
            );
        }
        Kind::Label {
            text,
            right_aligned,
        } => {
            if w.pressed && w.clickable {
                c.fill_rrect(r, radius, theme::PRESSED_BG);
            }
            if w.id == WidgetId::Elapsed || w.id == WidgetId::Total {
                c.text(
                    text,
                    r,
                    &c.fonts.time,
                    if w.enabled {
                        theme::TEXT
                    } else {
                        theme::TEXT_DIM
                    },
                );
            } else {
                let color = if w.enabled && *right_aligned {
                    theme::TEXT
                } else {
                    theme::TEXT_DIM
                };
                c.label(
                    text,
                    r,
                    if *right_aligned {
                        crate::draw::gfx::Align::Right
                    } else {
                        crate::draw::gfx::Align::Left
                    },
                    color,
                );
            }
        }
        Kind::Slider(s) => {
            draw_slider(c, r, w.id, s, w.enabled, w.pressed || w.focused);
            if w.focused {
                c.focus(r.inflate(5.0, 8.0), 10.0);
            }
            return Ok(());
        }
    }
    if w.focused {
        c.focus(r, radius);
    }
    Ok(())
}

fn draw_slider(c: &Canvas, rect: Rect, id: WidgetId, s: &Slider, enabled: bool, expanded: bool) {
    let th = if expanded { s.track_hover_h } else { s.track_h };
    let (_, cy) = rect.center();
    let track = Rect::new(rect.x, cy - th / 2.0, rect.w, th);
    let dim = if enabled { 1.0 } else { 0.5 };
    let volume = (id == WidgetId::Volume && !s.ticks.is_empty()).then(|| VolumeTrack::new(track.w));
    let knob = volume.as_ref().map_or(s.value, |v| v.knob(s.value));
    let played_x = track.x + track.w * knob;
    let buffered_x = track.x + track.w * s.buffered;
    for (a, b) in track_segments(&s.ticks) {
        let gap = theme::CHAPTER_GAP / 2.0;
        let (x0, x1) = if let Some(volume) = &volume {
            if a == 0.0 {
                (track.x, track.x + track.w * volume.normal_end)
            } else {
                (track.x + track.w * volume.boost_start, track.right())
            }
        } else {
            (
                track.x + track.w * a + if a > 0.0 { gap } else { 0.0 },
                track.x + track.w * b - if b < 1.0 { gap } else { 0.0 },
            )
        };
        let played_color = if id == WidgetId::Volume && (a > 0.0 || volume.is_none()) {
            theme::WARM
        } else {
            theme::SLIDER_PLAYED
        };
        if x1 <= x0 {
            continue;
        }
        let seg = Rect::new(x0, track.y, x1 - x0, track.h);
        c.push_clip(seg);
        c.fill_rrect(track, th / 2.0, theme::SLIDER_REST.faded(dim));
        if buffered_x > x0 {
            c.fill_rrect(
                Rect::new(track.x, track.y, buffered_x - track.x, track.h),
                th / 2.0,
                theme::SLIDER_BUFFERED.faded(dim),
            );
        }
        if played_x > x0 {
            c.fill_rrect(
                Rect::new(track.x, track.y, played_x - track.x, track.h),
                th / 2.0,
                played_color.faded(dim),
            );
        }
        c.pop_clip();
    }
    if enabled {
        if let Some((a, b)) = s.loop_points {
            let ax = track.x + track.w * a;
            if let Some(b) = b {
                let width = track.w * (b - a);
                c.fill_rrect(
                    Rect::new(ax, track.y, width.max(1.0), th),
                    (width / 2.0).clamp(0.0, th / 2.0),
                    theme::WARM,
                );
            } else {
                c.fill_rrect(
                    Rect::new(ax - 1.0, track.y - 4.0, 2.0, th + 8.0),
                    1.0,
                    theme::WARM,
                );
            }
        }
        let knob = if id == WidgetId::Seek {
            if expanded {
                theme::BAR_KNOB_HOVER_R
            } else {
                theme::BAR_KNOB_REST_R
            }
        } else {
            theme::BAR_KNOB_REST_R
        };
        let knob_color = if id == WidgetId::Seek {
            theme::WARM
        } else {
            theme::SLIDER_PLAYED
        };
        c.fill_circle(played_x, cy + 0.75, knob + 1.0, theme::Color::black(0.28));
        c.fill_circle(played_x, cy, knob, knob_color);
        if let Some(notch) = volume
            .as_ref()
            .and_then(|v| v.split_notch(track, played_x, cy, knob))
        {
            c.fill_rrect(notch, 0.5, theme::GLASS);
        }
    }
}

#[cfg(test)]
mod tests;
