//! What the controls show: the bar's widgets and how a playback view fills them (mirrors
//! windows/src/controls/bottom_bar.rs `BarView` / `apply_view`). No GTK in here.

use super::layout::{
    BarMode, LayoutParams, Rect, Shape, WidgetId, compute_layout_with_width, shape_of,
};
use super::volume::{NORMAL_FRACTION, NORMAL_VOLUME};
use crate::draw::icons::Icon;
use crate::platform::util::fmt_bar_time;
use crate::series::prompts::Prompt;
use crate::{i18n, theme};
use lanterna_core::{MediaProfile, VOLUME_MAX};

pub use lanterna_core::library::playlist::AbLoop;

/// The label of the A-B menu entry: what the next press does.
pub fn ab_menu_key(ab: AbLoop) -> crate::i18n::Key {
    match ab {
        AbLoop::Off => crate::i18n::Key::MenuRepeatAb,
        AbLoop::Point(_) => crate::i18n::Key::MenuSetPointB,
        AbLoop::Range(_, _) => crate::i18n::Key::MenuClearAb,
    }
}

/// What the bar shows; built by the controls from the playback state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BarView {
    pub has_media: bool,
    /// What the kind of the open file allows.
    pub profile: MediaProfile,
    pub position: f64,
    pub duration: f64,
    pub buffered: f64,
    pub paused: bool,
    /// Playback reached the end: play / pause offers to start again.
    pub ended: bool,
    pub volume: f64,
    pub muted: bool,
    pub has_previous: bool,
    pub has_next: bool,
    /// The file has at least one subtitle track.
    pub has_subtitles: bool,
    pub subtitles_on: bool,
    /// The picture is shown as a sphere: the flat-picture controls are off.
    pub is_360: bool,
    /// Another file was asked for and has not loaded yet.
    pub loading: bool,
    /// The picture is zoomed past Fit: the zoom button goes back to Fit.
    pub image_zoomed: bool,
    /// The slideshow runs.
    pub slideshow: bool,
    /// The playlist has more than one file, so a slideshow can start.
    pub can_slideshow: bool,
    /// The settings are open: the gear shows it.
    pub gear_open: bool,
    /// A TV is known and a file is open: the cast button is shown.
    pub cast_available: bool,
    /// The window is a remote control for a TV.
    pub casting: bool,
    /// The sound goes undecoded to a receiver: only it sets the volume.
    pub passthrough: bool,
    pub fullscreen: bool,
    pub show_remaining: bool,
    /// Chapter start times in seconds.
    pub chapters: Vec<f64>,
    /// The A-B repeat, drawn on the seek bar.
    pub ab_loop: AbLoop,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Icon {
        icon: Icon,
        size: f32,
    },
    Label {
        text: String,
        right_aligned: bool,
    },
    Slider(Slider),
    /// The skip and next-episode buttons above the bar; `None` while they are not offered.
    Prompt(Option<Prompt>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Slider {
    /// Position of the knob, 0..1.
    pub value: f32,
    /// Buffered extent, 0..1 (seek slider only).
    pub buffered: f32,
    /// The A-B repeat, 0..1: the first point alone, or both (seek slider only).
    pub loop_points: Option<(f32, Option<f32>)>,
    /// Chapter boundaries, 0..1.
    pub ticks: Vec<f32>,
    pub track_h: f32,
    pub track_hover_h: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Widget {
    pub id: WidgetId,
    pub kind: Kind,
    /// Panel-local rectangle.
    pub rect: Rect,
    pub enabled: bool,
    pub visible: bool,
    pub pressed: bool,
    /// Keyboard focus is shown as a ring.
    pub focused: bool,
    /// Animated hover amount 0..1.
    pub hover_t: f32,
    /// "Toggled on" look (subtitles shown).
    pub active: bool,
    /// Labels only: reacts to clicks (the times toggle the remaining time).
    pub clickable: bool,
}

impl Widget {
    fn new(id: WidgetId, kind: Kind) -> Widget {
        Widget {
            id,
            kind,
            rect: Rect::default(),
            enabled: true,
            visible: true,
            pressed: false,
            focused: false,
            hover_t: 0.0,
            active: false,
            clickable: false,
        }
    }

    pub fn is_interactive(&self) -> bool {
        self.visible && self.enabled && (shape_of(self.id) != Shape::Label || self.clickable)
    }

    pub fn slider(&self) -> Option<&Slider> {
        match &self.kind {
            Kind::Slider(s) => Some(s),
            _ => None,
        }
    }

    fn slider_mut(&mut self) -> Option<&mut Slider> {
        match &mut self.kind {
            Kind::Slider(s) => Some(s),
            _ => None,
        }
    }
}

pub struct Bar {
    pub widgets: Vec<Widget>,
    /// The width the bar has: all of `max_width`, except for the picture bar without a timeline,
    /// which is as wide as its controls.
    pub width: f32,
    /// The most the bar may take.
    max_width: f32,
    /// Picture-in-Picture: the compact bar with restore, play / pause and close.
    pub pip: bool,
    /// The compact audio window: one row of controls beside the cover.
    pub audio: bool,
    /// A picture is open: the bar of image mode.
    pub image: bool,
    /// The Picture-in-Picture button may be shown (not for audio files).
    pip_allowed: bool,
    /// The cast button takes part in the layout.
    pub cast: bool,
    play_pause: bool,
    timeline: bool,
    volume_expand_t: f32,
    elapsed_w: f32,
    total_w: f32,
    /// The playback view last applied (read by the accessibility tree).
    pub view: BarView,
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

/// Width of a time text before the real font is known: a digit is about 7.4 px, a wide character 13.
fn estimate_text_width(text: &str) -> f32 {
    text.chars()
        .map(|c| if c.len_utf8() >= 3 { 13.0 } else { 7.4 })
        .sum()
}

impl Bar {
    pub fn new() -> Bar {
        use crate::theme::*;
        let icon = |icon: Icon, size: f32| Kind::Icon { icon, size };
        let label = |right_aligned: bool| Kind::Label {
            text: String::new(),
            right_aligned,
        };
        let widgets = vec![
            Widget::new(
                WidgetId::Previous,
                icon(Icon::SkipPrevious, PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::PlayPause, icon(Icon::PlayArrow, BAR_ICON_SIZE)),
            Widget::new(WidgetId::Next, icon(Icon::SkipNext, PANEL_ICON_SIZE)),
            Widget::new(WidgetId::Mute, icon(Icon::VolumeUp, PANEL_ICON_SIZE)),
            Widget::new(
                WidgetId::Volume,
                slider(VOLUME_TRACK_H, VOLUME_TRACK_H + 2.0),
            ),
            Widget {
                clickable: true,
                ..Widget::new(WidgetId::Elapsed, label(true))
            },
            Widget::new(WidgetId::Seek, slider(SEEK_TRACK_H, SEEK_TRACK_HOVER_H)),
            Widget {
                clickable: true,
                ..Widget::new(WidgetId::Total, label(false))
            },
            Widget::new(
                WidgetId::Subtitles,
                icon(Icon::ClosedCaption, PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::Zoom, icon(Icon::ZoomIn, PANEL_ICON_SIZE)),
            Widget::new(WidgetId::Rotate, icon(Icon::RotateRight, PANEL_ICON_SIZE)),
            Widget::new(WidgetId::Slideshow, icon(Icon::Slideshow, PANEL_ICON_SIZE)),
            Widget::new(WidgetId::Settings, icon(Icon::Settings, PANEL_ICON_SIZE)),
            Widget::new(
                WidgetId::Pip,
                icon(Icon::PictureInPictureAlt, PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::Cast, icon(Icon::Cast, PANEL_ICON_SIZE)),
            Widget::new(
                WidgetId::Fullscreen,
                icon(Icon::Fullscreen, PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Restore,
                icon(Icon::FullscreenExit, PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::Close, icon(Icon::Close, PANEL_ICON_SIZE)),
            Widget::new(WidgetId::Skip, Kind::Prompt(None)),
            Widget::new(WidgetId::NextPlay, Kind::Prompt(None)),
        ];
        let mut bar = Bar {
            widgets,
            width: 0.0,
            max_width: 0.0,
            pip: false,
            audio: false,
            image: false,
            pip_allowed: true,
            cast: false,
            play_pause: true,
            timeline: true,
            volume_expand_t: 0.0,
            elapsed_w: 48.0,
            total_w: 56.0,
            view: BarView::default(),
        };
        bar.set_width(BAR_MAX_W);
        bar
    }

    pub fn widget(&self, id: WidgetId) -> Option<&Widget> {
        self.widgets.iter().find(|w| w.id == id)
    }

    pub fn widget_mut(&mut self, id: WidgetId) -> Option<&mut Widget> {
        self.widgets.iter_mut().find(|w| w.id == id)
    }

    fn mode(&self) -> BarMode {
        if self.pip {
            BarMode::Pip
        } else if self.audio {
            BarMode::Audio
        } else if self.image {
            BarMode::Image
        } else {
            BarMode::Full
        }
    }

    /// Switches between the full bar and the compact one of Picture-in-Picture.
    pub fn set_pip(&mut self, pip: bool) {
        if self.pip != pip {
            self.pip = pip;
            self.relayout();
        }
    }

    /// Switches between the full bar and the one of the compact audio window.
    pub fn set_audio(&mut self, audio: bool) {
        if self.audio != audio {
            self.audio = audio;
            self.relayout();
        }
    }

    /// Switches between the full bar and the one of a picture.
    pub fn set_image(&mut self, image: bool) {
        if self.image != image {
            self.image = image;
            self.relayout();
        }
    }

    /// How far the volume slider has opened, 0..1.
    pub fn volume_expand_t(&self) -> f32 {
        self.volume_expand_t
    }

    /// Opens the volume slider to `t` (0..1). Returns true when the layout changed.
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

    /// Re-lays out the widgets for a bar that may be `width` wide.
    pub fn set_width(&mut self, width: f32) {
        self.max_width = width;
        self.relayout();
    }

    /// The most the bar may take, whatever width its controls leave it.
    pub fn max_width(&self) -> f32 {
        self.max_width
    }

    fn relayout(&mut self) {
        let (width, layout) = compute_layout_with_width(&LayoutParams {
            width: self.max_width,
            mode: self.mode(),
            pip_allowed: self.pip_allowed,
            cast: self.cast,
            play_pause: self.play_pause,
            timeline: self.timeline,
            volume_expand_t: self.volume_expand_t,
            elapsed_w: self.elapsed_w,
            total_w: self.total_w,
        });
        self.width = width;
        for w in &mut self.widgets {
            if matches!(w.kind, Kind::Prompt(_)) {
                continue;
            }
            match layout.iter().find(|(id, _)| *id == w.id) {
                Some((_, r)) => {
                    w.rect = *r;
                    w.visible = true;
                }
                None => w.visible = false,
            }
        }
        self.place_prompts();
    }

    /// Shows, changes or removes one of the buttons above the bar (`Skip` or `NextPlay`). Returns
    /// true when anything changed.
    pub fn set_prompt(&mut self, id: WidgetId, prompt: Option<Prompt>) -> bool {
        let Some(w) = self.widget_mut(id) else {
            return false;
        };
        let Kind::Prompt(current) = &mut w.kind else {
            return false;
        };
        if *current == prompt {
            return false;
        }
        if prompt.is_none() {
            // A button that goes away takes its pointer and keyboard state with it.
            w.hover_t = 0.0;
            w.pressed = false;
            w.focused = false;
        }
        let Kind::Prompt(current) = &mut w.kind else {
            return false;
        };
        *current = prompt;
        self.place_prompts();
        true
    }

    /// The button of `id` as it is offered now.
    pub fn prompt(&self, id: WidgetId) -> Option<&Prompt> {
        match &self.widget(id)?.kind {
            Kind::Prompt(p) => p.as_ref(),
            _ => None,
        }
    }

    /// Whether the next-episode fill still moves (the layer then redraws every frame).
    pub fn countdown_animating(&self, now: std::time::Instant) -> bool {
        self.prompt(WidgetId::NextPlay)
            .and_then(|p| p.countdown)
            .is_some_and(|c| c.animating(now))
    }

    /// Puts the buttons above the bar: skip at the left or right end, next episode at the right.
    /// The skip button gives way when it would touch the next-episode one.
    fn place_prompts(&mut self) {
        let width = self.width;
        let fixed = |p: &Option<Prompt>| {
            p.as_ref()
                .filter(|p| p.fits(width))
                .map(|p| (p.place(width), p.end))
        };
        let get = |bar: &Bar, id| match bar.widget(id).map(|w| &w.kind) {
            Some(Kind::Prompt(p)) => p.clone(),
            _ => None,
        };
        let next = fixed(&get(self, WidgetId::NextPlay));
        let skip = fixed(&get(self, WidgetId::Skip))
            .filter(|(r, end)| next.is_none_or(|(n, _)| !end && r.right() + 10.0 <= n.x));
        for (id, placed) in [(WidgetId::NextPlay, next), (WidgetId::Skip, skip)] {
            if let Some(w) = self.widget_mut(id) {
                w.visible = placed.is_some();
                if let Some((r, _)) = placed {
                    w.rect = r;
                }
            }
        }
    }

    /// The button under the point (bar coordinates), whether or not the bar itself is shown.
    pub fn prompt_hit(&self, x: f32, y: f32) -> Option<WidgetId> {
        self.widgets
            .iter()
            .find(|w| {
                matches!(w.kind, Kind::Prompt(_)) && w.is_interactive() && w.rect.contains(x, y)
            })
            .map(|w| w.id)
    }

    /// Topmost enabled interactive widget under the point (bar-local). A control drawn under the
    /// point wins over the padded target of a slider next to it.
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
            .find(|w| w.is_interactive() && super::layout::hit_rect(w.id, w.rect).contains(x, y))
            .map(|w| w.id)
    }

    /// A shown control that is disabled under the point (bar-local): it has a tooltip too, which
    /// says why it does nothing.
    pub fn disabled_hit(&self, x: f32, y: f32) -> Option<WidgetId> {
        self.widgets
            .iter()
            .rev()
            .find(|w| {
                w.visible && !w.enabled && super::layout::hit_rect(w.id, w.rect).contains(x, y)
            })
            .map(|w| w.id)
    }

    /// True when the pointer sits on the speaker button, the open slider, or the gap between them
    /// while the volume slider is open.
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
        let hr = super::layout::hit_rect(vol.id, vol.rect);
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
        let mut items: Vec<&Widget> = self
            .widgets
            .iter()
            .filter(|w| w.is_interactive() && !matches!(w.kind, Kind::Prompt(_)))
            .collect();
        items.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
        // The buttons above the bar come after the bar itself: skip first, then next episode.
        let prompts = self
            .widgets
            .iter()
            .filter(|w| w.is_interactive() && matches!(w.kind, Kind::Prompt(_)));
        items.into_iter().chain(prompts).map(|w| w.id).collect()
    }

    /// Whether Tab can reach `id` now: it is shown and enabled.
    pub fn can_focus(&self, id: WidgetId) -> bool {
        self.widget(id).is_some_and(Widget::is_interactive)
    }

    /// `id` if it can be reached now, otherwise the nearest control that can, in the bar's order
    /// (the one before it on a tie).
    pub fn nearest_interactive(&self, id: WidgetId) -> Option<WidgetId> {
        if self.can_focus(id) {
            return Some(id);
        }
        let origin = self.widgets.iter().position(|w| w.id == id)?;
        self.widgets
            .iter()
            .enumerate()
            .filter(|(_, w)| w.is_interactive())
            .min_by_key(|&(i, _)| (i.abs_diff(origin), usize::from(i > origin)))
            .map(|(_, w)| w.id)
    }

    /// The widgets screen readers list, in visual order. The volume slider is always among them,
    /// right after the speaker, even while it is closed (then it has no width).
    pub fn a11y_widgets(&self) -> Vec<Widget> {
        let mut items: Vec<&Widget> = self.widgets.iter().filter(|w| w.visible).collect();
        items.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
        let mut out = Vec::with_capacity(items.len() + 1);
        let mut has_volume = items.iter().any(|w| w.id == WidgetId::Volume);
        for w in items {
            out.push(w.clone());
            if w.id == WidgetId::Mute && !has_volume && !self.pip {
                has_volume = true;
                if let Some(volume) = self.widget(WidgetId::Volume) {
                    let mut closed = volume.clone();
                    closed.visible = true;
                    closed.rect = Rect::new(w.rect.right(), w.rect.center().1 - 2.0, 0.0, 4.0);
                    out.push(closed);
                }
            }
        }
        out
    }

    /// Copies the playback view into the widgets. Returns true when anything visible changed.
    pub fn apply_view(&mut self, v: &BarView) -> bool {
        let before = self.widgets.clone();
        let dur = v.duration.max(0.0);
        let zeros = if dur > 0.0 {
            fmt_bar_time(dur)
                .chars()
                .map(|c| if c.is_ascii_digit() { '0' } else { c })
                .collect::<String>()
        } else {
            "0:00".to_string()
        };
        let next_elapsed_w = estimate_text_width(&zeros) + theme::BAR_TIME_PAD;
        let next_total_w = estimate_text_width(&if dur > 0.0 {
            i18n::remaining_time_text(&zeros)
        } else {
            "0:00".to_string()
        }) + theme::BAR_TIME_PAD;
        if self.cast != v.cast_available
            || self.pip_allowed != v.profile.pip
            || self.play_pause != v.profile.play_pause
            || self.timeline != v.profile.timeline
            || (self.elapsed_w - next_elapsed_w).abs() > 0.5
            || (self.total_w - next_total_w).abs() > 0.5
        {
            self.cast = v.cast_available;
            self.pip_allowed = v.profile.pip;
            self.play_pause = v.profile.play_pause;
            self.timeline = v.profile.timeline;
            self.elapsed_w = next_elapsed_w;
            self.total_w = next_total_w;
            self.relayout();
        }
        if self.view != *v {
            self.view = v.clone();
        }
        let frac = |t: f64| {
            if dur > 0.0 {
                (t / dur).clamp(0.0, 1.0) as f32
            } else {
                0.0
            }
        };
        let set = |bar: &mut Bar, id: WidgetId, f: &dyn Fn(&mut Widget)| {
            if let Some(w) = bar.widget_mut(id) {
                f(w);
            }
        };
        let (play_icon_s, icon_s) = if self.audio {
            (20.0, 18.0)
        } else {
            (theme::BAR_ICON_SIZE, theme::PANEL_ICON_SIZE)
        };
        set(self, WidgetId::Previous, &|w| {
            w.enabled = v.has_previous;
            w.kind = Kind::Icon {
                icon: Icon::SkipPrevious,
                size: icon_s,
            };
        });
        set(self, WidgetId::PlayPause, &|w| {
            w.enabled = v.has_media;
            w.kind = Kind::Icon {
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
            w.kind = Kind::Icon {
                icon: Icon::SkipNext,
                size: icon_s,
            };
        });
        let clickable_time = v.has_media && dur > 0.0;
        set(self, WidgetId::Elapsed, &|w| {
            w.enabled = v.has_media;
            w.clickable = clickable_time;
            w.kind = Kind::Label {
                text: fmt_bar_time(v.position),
                right_aligned: false,
            };
        });
        let total_text = if v.show_remaining && dur > 0.0 {
            i18n::remaining_time(dur - v.position)
        } else {
            fmt_bar_time(dur)
        };
        set(self, WidgetId::Total, &|w| {
            w.enabled = v.has_media;
            w.clickable = clickable_time;
            w.kind = Kind::Label {
                text: total_text.clone(),
                right_aligned: false,
            };
        });
        set(self, WidgetId::Seek, &|w| {
            w.enabled = v.has_media && dur > 0.0;
            if let Some(s) = w.slider_mut() {
                s.value = frac(v.position);
                s.buffered = frac(v.buffered).max(s.value);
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
            w.kind = Kind::Icon {
                icon: if silent {
                    Icon::VolumeOff
                } else if v.volume < 50.0 {
                    Icon::VolumeDown
                } else {
                    Icon::VolumeUp
                },
                size: icon_s,
            };
        });
        set(self, WidgetId::Volume, &|w| {
            if let Some(s) = w.slider_mut() {
                let max = if v.casting {
                    f64::from(NORMAL_VOLUME)
                } else {
                    VOLUME_MAX
                };
                s.value = if v.muted {
                    0.0
                } else {
                    (v.volume / max).clamp(0.0, 1.0) as f32
                };
                // The tick is the 100 % mark: it splits the track into the normal and boost parts.
                s.ticks.clear();
                if !v.casting {
                    s.ticks.push(NORMAL_FRACTION);
                }
            }
        });
        set(self, WidgetId::Subtitles, &|w| {
            w.enabled = v.has_media && v.has_subtitles;
            w.active = v.has_subtitles && v.subtitles_on;
            w.kind = Kind::Icon {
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
            w.kind = Kind::Icon {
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
            w.kind = Kind::Icon {
                icon: Icon::RotateRight,
                size: icon_s,
            };
        });
        set(self, WidgetId::Slideshow, &|w| {
            w.enabled = v.has_media && v.profile.slideshow && (v.slideshow || v.can_slideshow);
            w.active = v.slideshow;
            w.kind = Kind::Icon {
                icon: Icon::Slideshow,
                size: icon_s,
            };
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
            w.kind = Kind::Icon {
                icon: if v.casting {
                    Icon::CastConnected
                } else {
                    Icon::Cast
                },
                size: icon_s,
            };
        });
        set(self, WidgetId::Fullscreen, &|w| {
            w.kind = Kind::Icon {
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
}

#[cfg(test)]
mod tests;
