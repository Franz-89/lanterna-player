//! The floating control bar: layout, model synchronisation and drawing.

use crate::draw::gfx::{Canvas, Result};
use crate::draw::icons::Icon;
use crate::draw::widgets::{Kind, Slider, Widget, WidgetId, track_segments};
use crate::panels::settings::preferences::AbLoop;
use crate::platform::util::{Rect, fmt_bar_time};
use crate::strings;
use crate::theme;

/// What the bar shows; built by the app from the playback state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BarView {
    pub has_media: bool,
    pub audio_mode: bool,
    pub position: f64,
    pub duration: f64,
    pub buffered: f64,
    pub paused: bool,
    pub ended: bool,
    pub volume: f64,
    pub muted: bool,
    pub has_playlist: bool,
    pub has_next: bool,
    pub has_subtitles: bool,
    pub subtitles_on: bool,
    /// A TV is known: the cast button is shown.
    pub cast_available: bool,
    /// The window is a remote control for a TV.
    pub casting: bool,
    pub fullscreen: bool,
    pub show_remaining: bool,
    /// Chapter start times in seconds.
    pub chapters: Vec<f64>,
    /// Current chapter label (`None` when the file has no chapters).
    pub chapter_name: Option<String>,
    pub ab_loop: AbLoop,
}

/// Which set of controls the bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BarMode {
    #[default]
    Full,
    /// Picture-in-Picture: restore, play/pause and close only.
    Pip,
    /// Two rows of controls to the right of the cover in the compact audio window.
    Audio,
}

impl BarMode {
    pub fn height(self) -> f32 {
        match self {
            BarMode::Full => theme::BAR_TWO_ROW_H,
            BarMode::Pip => theme::PIP_BAR_H,
            BarMode::Audio => theme::AUDIO_BAR_H,
        }
    }

    pub fn margin(self) -> f32 {
        match self {
            BarMode::Full => theme::BAR_MARGIN,
            BarMode::Pip => theme::PIP_BAR_MARGIN,
            BarMode::Audio => theme::AUDIO_PAD,
        }
    }
}

/// Inputs to the responsive two-row bar layout.
#[derive(Debug, Clone, Copy)]
pub struct LayoutParams {
    pub width: f32,
    pub mode: BarMode,
    pub has_playlist: bool,
    pub has_chapter: bool,
    pub pip_allowed: bool,
    pub cast: bool,
    pub volume_expand_t: f32,
    pub time_w: f32,
    pub chapter_w: f32,
}

impl Default for LayoutParams {
    fn default() -> Self {
        Self {
            width: theme::BAR_MAX_W,
            mode: BarMode::Full,
            has_playlist: true,
            has_chapter: false,
            pip_allowed: true,
            cast: false,
            volume_expand_t: 0.0,
            time_w: 110.0,
            chapter_w: 140.0,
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
        has_chapter: mode == BarMode::Full,
        ..LayoutParams::default()
    })
}

/// Computes panel-local widget rectangles for `p`.
pub fn compute_layout_params(p: &LayoutParams) -> Vec<(WidgetId, Rect)> {
    use theme::*;
    if p.mode == BarMode::Pip {
        let cy = p.mode.height() / 2.0;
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
    let pad = if is_audio { 8.0 } else { BAR_PAD };
    let btn_s = if is_audio { 32.0 } else { BAR_BUTTON_SIZE };
    let btn_gap = BAR_BUTTON_GAP;
    let group_gap = if is_audio { 8.0 } else { BAR_GROUP_GAP };
    let vol_max = if is_audio { 48.0 } else { BAR_VOLUME_W };
    let seek_cy = if is_audio {
        14.0
    } else {
        BAR_TOP_PAD + BAR_PROGRESS_ROW_H / 2.0
    };
    let ctrl_cy = if is_audio {
        44.0
    } else {
        BAR_TOP_PAD + BAR_PROGRESS_ROW_H + BAR_CONTROLS_ROW_H / 2.0
    };
    let time_gap = if is_audio { 6.0 } else { 8.0 };
    let show_cc_gear_fs = !is_audio;

    let seek_w = (p.width - 2.0 * pad).max(20.0);
    let mut out = vec![(
        WidgetId::Seek,
        Rect::new(pad, seek_cy - SEEK_TRACK_H / 2.0, seek_w, SEEK_TRACK_H),
    )];

    let mut show_next = p.has_playlist;
    let mut show_pip = !is_audio && p.pip_allowed;
    let mut show_cast = p.cast;
    let time_w = p.time_w.max(40.0);

    let right_width = |pip: bool, cast: bool| -> f32 {
        if show_cc_gear_fs {
            let count = 3 + usize::from(pip) + usize::from(cast);
            count as f32 * btn_s + (count - 1) as f32 * btn_gap
        } else if cast {
            btn_s
        } else {
            0.0
        }
    };

    let left_width = |next: bool, tw: f32, vol_w: f32, chapter_w: Option<f32>| -> f32 {
        btn_s
            + if next { btn_gap + btn_s } else { 0.0 }
            + btn_gap
            + btn_s
            + if vol_w > 0.0 { 4.0 + vol_w } else { 0.0 }
            + time_gap
            + tw
            + chapter_w.map_or(0.0, |cw| 8.0 + cw)
    };

    let fits = |next: bool, pip: bool, cast: bool, chapter_w: Option<f32>| -> bool {
        let rw = right_width(pip, cast);
        // Reserve the expanded volume slider so hovering the speaker never loses the slider or
        // shifts optional controls out of the bar.
        let lw = left_width(next, time_w, vol_max, chapter_w);
        pad + lw + if rw > 0.0 { group_gap + rw } else { 0.0 } + pad <= p.width + 0.01
    };

    // Hide in fixed order until the row fits: chapter name, Next, Picture-in-Picture, Cast.
    let mut chapter_w = if !is_audio && p.has_chapter {
        let rw = right_width(show_pip, show_cast);
        let lw_no_chap = left_width(show_next, time_w, vol_max, None);
        let avail =
            p.width - pad - lw_no_chap - if rw > 0.0 { group_gap + rw } else { 0.0 } - pad - 8.0;
        (avail >= CHAPTER_LABEL_MIN_W).then(|| {
            p.chapter_w
                .clamp(CHAPTER_LABEL_MIN_W, CHAPTER_LABEL_MAX_W)
                .min(avail)
        })
    } else {
        None
    };

    if !fits(show_next, show_pip, show_cast, chapter_w) {
        show_next = false;
    }
    if !fits(show_next, show_pip, show_cast, chapter_w) {
        show_pip = false;
    }
    if !fits(show_next, show_pip, show_cast, chapter_w) {
        show_cast = false;
    }

    let vol_w_target = vol_max * p.volume_expand_t.clamp(0.0, 1.0);
    let rw = right_width(show_pip, show_cast);
    // In audio mode keep a usable slider while allowing a long measured time label to fit.
    let min_vol_reserve = if is_audio {
        vol_w_target.min(32.0)
    } else {
        vol_w_target
    };
    let max_time_w = (p.width
        - pad
        - (btn_s + if show_next { btn_gap + btn_s } else { 0.0 } + btn_gap + btn_s + time_gap)
        - if min_vol_reserve > 0.0 {
            4.0 + min_vol_reserve
        } else {
            0.0
        }
        - if rw > 0.0 { group_gap + rw } else { 0.0 }
        - pad)
        .max(40.0);
    let time_w = time_w.min(max_time_w);

    let mut vol_w = vol_w_target;
    if vol_w > 0.0 {
        let lw_no_vol = left_width(show_next, time_w, 0.0, chapter_w);
        let free =
            (p.width - pad - lw_no_vol - if rw > 0.0 { group_gap + rw } else { 0.0 } - pad - 4.0)
                .max(0.0);
        if vol_w > free {
            if let Some(cw) = chapter_w.as_mut() {
                let extra = (*cw - CHAPTER_LABEL_MIN_W).max(0.0);
                let take = (vol_w - free).min(extra);
                *cw -= take;
            }
            let lw_no_vol = left_width(show_next, time_w, 0.0, chapter_w);
            let free2 = (p.width
                - pad
                - lw_no_vol
                - if rw > 0.0 { group_gap + rw } else { 0.0 }
                - pad
                - 4.0)
                .max(0.0);
            vol_w = vol_w.min(free2);
        }
    }

    let btn = |x: f32| Rect::new(x, ctrl_cy - btn_s / 2.0, btn_s, btn_s);
    let mut x = pad;
    out.push((WidgetId::PlayPause, btn(x)));
    x += btn_s;
    if show_next {
        x += btn_gap;
        out.push((WidgetId::Next, btn(x)));
        x += btn_s;
    }
    x += btn_gap;
    out.push((WidgetId::Mute, btn(x)));
    x += btn_s;
    if vol_w >= 8.0 {
        out.push((
            WidgetId::Volume,
            Rect::new(
                x + 4.0,
                ctrl_cy - VOLUME_TRACK_H / 2.0,
                vol_w,
                VOLUME_TRACK_H,
            ),
        ));
    }
    if vol_w > 0.0 {
        x += 4.0 + vol_w;
    }
    x += time_gap;
    out.push((WidgetId::Time, Rect::new(x, ctrl_cy - 16.0, time_w, 32.0)));
    x += time_w;
    if let Some(cw) = chapter_w {
        out.push((
            WidgetId::Chapter,
            Rect::new(x + 8.0, ctrl_cy - 16.0, cw, 32.0),
        ));
    }

    if rw > 0.0 {
        let mut rx = p.width - pad - rw;
        if show_cc_gear_fs {
            out.push((WidgetId::Subtitles, btn(rx)));
            rx += btn_s + btn_gap;
            out.push((WidgetId::Settings, btn(rx)));
            rx += btn_s + btn_gap;
            if show_pip {
                out.push((WidgetId::Pip, btn(rx)));
                rx += btn_s + btn_gap;
            }
            if show_cast {
                out.push((WidgetId::Cast, btn(rx)));
                rx += btn_s + btn_gap;
            }
            out.push((WidgetId::Fullscreen, btn(rx)));
        } else if show_cast {
            out.push((WidgetId::Cast, btn(rx)));
        }
    }
    out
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
    pub mode: BarMode,
    has_playlist: bool,
    has_chapter: bool,
    pip_allowed: bool,
    /// The cast button takes part in the layout.
    cast: bool,
    volume_expand_t: f32,
    time_w: f32,
    chapter_w: f32,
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
                WidgetId::Seek,
                slider(theme::SEEK_TRACK_H, theme::SEEK_TRACK_HOVER_H),
            ),
            Widget::new(
                WidgetId::PlayPause,
                icon(Icon::PlayArrow, theme::BAR_ICON_SIZE),
            ),
            Widget::new(WidgetId::Next, icon(Icon::SkipNext, theme::BAR_ICON_SIZE)),
            Widget::new(WidgetId::Mute, icon(Icon::VolumeUp, theme::BAR_ICON_SIZE)),
            Widget::new(
                WidgetId::Volume,
                slider(theme::VOLUME_TRACK_H, theme::VOLUME_TRACK_H + 2.0),
            ),
            Widget {
                clickable: true,
                ..Widget::new(WidgetId::Time, label(false))
            },
            Widget {
                clickable: true,
                ..Widget::new(WidgetId::Chapter, label(false))
            },
            Widget::new(
                WidgetId::Subtitles,
                icon(Icon::ClosedCaption, theme::BAR_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Settings,
                icon(Icon::Settings, theme::BAR_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Pip,
                icon(Icon::PictureInPictureAlt, theme::BAR_ICON_SIZE),
            ),
            Widget::new(WidgetId::Cast, icon(Icon::Cast, theme::BAR_ICON_SIZE)),
            Widget::new(
                WidgetId::Fullscreen,
                icon(Icon::Fullscreen, theme::BAR_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Restore,
                icon(Icon::FullscreenExit, theme::BAR_ICON_SIZE),
            ),
            Widget::new(WidgetId::Close, icon(Icon::Close, theme::BAR_ICON_SIZE)),
        ];
        let mut bar = BottomBar {
            widgets,
            width: 0.0,
            mode: BarMode::Full,
            has_playlist: false,
            has_chapter: false,
            pip_allowed: true,
            cast: false,
            volume_expand_t: 0.0,
            time_w: 110.0,
            chapter_w: 140.0,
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

    /// Re-lays out the widgets for a bar `width` dip wide.
    pub fn set_width(&mut self, width: f32) {
        self.width = width;
        self.relayout();
    }

    fn relayout(&mut self) {
        let layout = compute_layout_params(&LayoutParams {
            width: self.width,
            mode: self.mode,
            has_playlist: self.has_playlist,
            has_chapter: self.has_chapter,
            pip_allowed: self.pip_allowed,
            cast: self.cast,
            volume_expand_t: self.volume_expand_t,
            time_w: self.time_w,
            chapter_w: self.chapter_w,
        });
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
        let hit_h = if w.id == WidgetId::Seek {
            theme::BAR_PROGRESS_ROW_H
        } else {
            theme::SLIDER_HIT_H
        };
        w.hit_rect(hit_h)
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
        // Top progress row first, then bottom controls row left-to-right.
        items.sort_by(|a, b| {
            let row_a = (a.id != WidgetId::Seek) as u8;
            let row_b = (b.id != WidgetId::Seek) as u8;
            row_a.cmp(&row_b).then_with(|| {
                a.rect
                    .x
                    .partial_cmp(&b.rect.x)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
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
        let same_row = |wid: WidgetId| (wid == WidgetId::Seek) == (id == WidgetId::Seek);
        self.widgets
            .iter()
            .enumerate()
            .filter(|(_, w)| w.is_interactive())
            .min_by_key(|&(i, w)| {
                (
                    u8::from(!same_row(w.id)),
                    i.abs_diff(origin_idx),
                    usize::from(i > origin_idx),
                )
            })
            .map(|(_, w)| w.id)
    }

    /// Visible bar widgets in visual reading order, always including Volume after Mute so
    /// screen readers can reach the volume slider even while it is collapsed.
    pub fn a11y_order(&self) -> Vec<WidgetId> {
        let mut items: Vec<&Widget> = self.widgets.iter().filter(|w| w.visible).collect();
        items.sort_by(|a, b| {
            let row_a = (a.id != WidgetId::Seek) as u8;
            let row_b = (b.id != WidgetId::Seek) as u8;
            row_a.cmp(&row_b).then_with(|| {
                a.rect
                    .x
                    .partial_cmp(&b.rect.x)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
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
        measured_time_w: Option<f32>,
        measured_chapter_w: Option<f32>,
    ) -> bool {
        let before = self.widgets.clone();
        let dur = v.duration.max(0.0);
        let next_time_w = measured_time_w.unwrap_or_else(|| {
            let longest_time = if dur > 0.0 {
                let total = fmt_bar_time(dur);
                let zeros: String = total
                    .chars()
                    .map(|c| if c.is_ascii_digit() { '0' } else { c })
                    .collect();
                format!(
                    "{} / {total}",
                    strings::text_with(strings::Key::RemainingTime, &[("time", &zeros)])
                )
            } else {
                "0:00:00".to_string()
            };
            estimate_text_width(&longest_time) + theme::BAR_TIME_PAD
        });
        let next_chapter_w = v.chapter_name.as_deref().map_or(self.chapter_w, |name| {
            measured_chapter_w.unwrap_or_else(|| estimate_text_width(name) + theme::BAR_TIME_PAD)
        });
        let pip_allowed = !v.audio_mode;
        let has_chapter = v.chapter_name.is_some();
        if self.cast != v.cast_available
            || self.has_playlist != v.has_playlist
            || self.has_chapter != has_chapter
            || self.pip_allowed != pip_allowed
            || (self.time_w - next_time_w).abs() > 0.5
            || (self.chapter_w - next_chapter_w).abs() > 0.5
        {
            self.cast = v.cast_available;
            self.has_playlist = v.has_playlist;
            self.has_chapter = has_chapter;
            self.pip_allowed = pip_allowed;
            self.time_w = next_time_w;
            self.chapter_w = next_chapter_w;
            self.relayout();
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
                f(w);
            }
        };
        let icon_s = if self.mode == BarMode::Audio {
            20.0
        } else {
            theme::BAR_ICON_SIZE
        };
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
                size: icon_s,
            };
        });
        set(self, WidgetId::Next, &|w| {
            w.enabled = v.has_next;
            w.kind = Kind::IconButton {
                icon: Icon::SkipNext,
                size: icon_s,
            };
        });
        let time_text = if dur > 0.0 {
            let left = if v.show_remaining {
                strings::remaining_time(dur - v.position)
            } else {
                fmt_bar_time(v.position)
            };
            format!("{left} / {}", fmt_bar_time(dur))
        } else {
            fmt_bar_time(v.position)
        };
        set(self, WidgetId::Time, &|w| {
            w.enabled = v.has_media;
            w.clickable = v.has_media && dur > 0.0;
            w.kind = Kind::Label {
                text: time_text.clone(),
                right_aligned: false,
            };
        });
        set(self, WidgetId::Chapter, &|w| {
            w.enabled = v.has_media && has_chapter;
            w.clickable = has_chapter;
            w.kind = Kind::Label {
                text: v.chapter_name.clone().unwrap_or_default(),
                right_aligned: false,
            };
        });
        set(self, WidgetId::Seek, &|w| {
            w.enabled = v.has_media && dur > 0.0;
            // time-pos arrives many times a second: move the knob and the buffered fill only by a
            // visible amount (a quarter dip, under half a pixel up to 200% scale), so an unchanged
            // picture costs no redraw. Matters in the audio window, where the bar never hides.
            let min_step = 0.25 / w.rect.w.max(1.0);
            if let Some(s) = w.slider_mut() {
                let (value, buffered) = (frac(v.position), frac(v.buffered));
                if (value - s.value).abs() >= min_step || value == 0.0 || value == 1.0 {
                    s.value = value;
                }
                if (buffered - s.buffered).abs() >= min_step || buffered <= s.value {
                    s.buffered = buffered.max(s.value);
                }
                s.ticks = v.chapters.iter().map(|c| frac(*c)).collect();
                s.loop_points = match v.ab_loop {
                    AbLoop::Off => None,
                    AbLoop::Point(a) => Some((frac(a), None)),
                    AbLoop::Range(a, b) => Some((frac(a), Some(frac(b)))),
                };
            }
        });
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
        set(self, WidgetId::Volume, &|w| {
            if let Some(s) = w.slider_mut() {
                s.value = if v.muted {
                    0.0
                } else {
                    (v.volume / 100.0).clamp(0.0, 1.0) as f32
                };
            }
        });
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
        set(self, WidgetId::Settings, &|w| {
            w.enabled = v.has_media;
        });
        set(self, WidgetId::Pip, &|w| {
            w.enabled = v.has_media && !v.audio_mode;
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
        before != self.widgets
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
            } else if w.id == WidgetId::Cast && w.active {
                theme::WARM
            } else {
                theme::ICON
            };
            c.icon(*icon, r, *size, color)?;
            if w.id == WidgetId::Subtitles && w.active {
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
            if w.id == WidgetId::Time {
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
            } else if w.id == WidgetId::Chapter {
                c.text(text, r.inflate(-8.0, 0.0), &c.fonts.chapter, theme::TEXT);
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
    let played_x = track.x + track.w * s.value;
    let buffered_x = track.x + track.w * s.buffered;
    let played_color = if id == WidgetId::Volume {
        theme::WARM
    } else {
        theme::SLIDER_PLAYED
    };
    for (a, b) in track_segments(&s.ticks) {
        let gap = theme::CHAPTER_GAP / 2.0;
        let x0 = track.x + track.w * a + if a > 0.0 { gap } else { 0.0 };
        let x1 = track.x + track.w * b - if b < 1.0 { gap } else { 0.0 };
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
    }
}

#[cfg(test)]
mod tests;
