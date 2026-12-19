//! What the controls show: the bar's widgets and how a playback view fills them (mirrors
//! windows/src/controls/bottom_bar.rs `BarView` / `apply_view`). No GTK in here.

use super::layout::{Rect, Shape, WidgetId, compute_audio_layout, compute_layout_with, shape_of};
use crate::platform::util::fmt_time;

/// Vector icons drawn by `icons.rs`; the shapes follow the Segoe Fluent Icons glyphs of Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Play,
    Pause,
    Previous,
    Next,
    VolumeHigh,
    VolumeMid,
    VolumeLow,
    Mute,
    Subtitles,
    /// A TV: casting.
    Tv,
    Fullscreen,
    Windowed,
    Folder,
    Close,
    ChevronLeft,
    ChevronRight,
}

/// The A-B repeat of the open file: nothing, a first point waiting for the second, or the range
/// that loops. Seconds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum AbLoop {
    #[default]
    Off,
    Point(f64),
    Range(f64, f64),
}

impl AbLoop {
    /// What pressing B does at `position`: the first press sets A, the second sets B (in either
    /// order), the third clears. An empty range and a position that is not a time are ignored.
    pub fn advance(self, position: f64) -> AbLoop {
        if matches!(self, AbLoop::Range(_, _)) {
            return AbLoop::Off;
        }
        if !position.is_finite() || position < 0.0 {
            return self;
        }
        match self {
            AbLoop::Off => AbLoop::Point(position),
            AbLoop::Point(a) if (position - a).abs() >= 0.001 => {
                AbLoop::Range(a.min(position), a.max(position))
            }
            _ => self,
        }
    }

    /// The range mpv loops over, once both points are set.
    pub fn range(self) -> Option<(f64, f64)> {
        match self {
            AbLoop::Range(a, b) => Some((a, b)),
            _ => None,
        }
    }

    /// The label of the menu entry: what the next press does.
    pub fn menu_key(self) -> crate::i18n::Key {
        match self {
            AbLoop::Off => crate::i18n::Key::MenuRepeatAb,
            AbLoop::Point(_) => crate::i18n::Key::MenuSetPointB,
            AbLoop::Range(_, _) => crate::i18n::Key::MenuClearAb,
        }
    }
}

/// What the bar shows; built by the controls from the playback state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BarView {
    pub has_media: bool,
    pub position: f64,
    pub duration: f64,
    pub buffered: f64,
    pub paused: bool,
    pub volume: f64,
    pub muted: bool,
    pub has_previous: bool,
    pub has_next: bool,
    pub subtitles_on: bool,
    /// A TV is known and a file is open: the cast button is shown.
    pub cast_available: bool,
    /// The window is a remote control for a TV.
    pub casting: bool,
    pub fullscreen: bool,
    pub show_remaining: bool,
    /// Chapter start times in seconds.
    pub chapters: Vec<f64>,
    /// The A-B repeat, drawn on the seek bar.
    pub ab_loop: AbLoop,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Icon(Icon),
    Label { text: String, right_aligned: bool },
    Slider(Slider),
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
    /// Labels only: reacts to clicks (the total time toggles remaining time).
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
    pub width: f32,
    /// Picture-in-Picture: the compact bar with restore, play / pause and close.
    pub pip: bool,
    /// The compact audio window: two rows of controls beside the cover.
    pub audio: bool,
    /// The cast button takes part in the layout.
    pub cast: bool,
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

impl Bar {
    pub fn new() -> Bar {
        use crate::theme::*;
        let label = |right_aligned: bool| Kind::Label {
            text: String::new(),
            right_aligned,
        };
        let widgets = vec![
            Widget::new(WidgetId::Previous, Kind::Icon(Icon::Previous)),
            Widget::new(WidgetId::PlayPause, Kind::Icon(Icon::Play)),
            Widget::new(WidgetId::Next, Kind::Icon(Icon::Next)),
            Widget::new(WidgetId::Elapsed, label(true)),
            Widget::new(WidgetId::Seek, slider(SEEK_TRACK_H, SEEK_TRACK_HOVER_H)),
            Widget {
                clickable: true,
                ..Widget::new(WidgetId::Total, label(false))
            },
            Widget::new(WidgetId::Mute, Kind::Icon(Icon::VolumeHigh)),
            Widget::new(
                WidgetId::Volume,
                slider(VOLUME_TRACK_H, VOLUME_TRACK_H + 2.0),
            ),
            Widget::new(WidgetId::Subtitles, Kind::Icon(Icon::Subtitles)),
            Widget::new(WidgetId::Cast, Kind::Icon(Icon::Tv)),
            Widget::new(WidgetId::Fullscreen, Kind::Icon(Icon::Fullscreen)),
            Widget::new(WidgetId::Restore, Kind::Icon(Icon::Windowed)),
            Widget::new(WidgetId::Close, Kind::Icon(Icon::Close)),
        ];
        let mut bar = Bar {
            widgets,
            width: 0.0,
            pip: false,
            audio: false,
            cast: false,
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

    /// Switches between the full bar and the compact one of Picture-in-Picture.
    pub fn set_pip(&mut self, pip: bool) {
        if self.pip != pip {
            self.pip = pip;
            self.set_width(self.width);
        }
    }

    /// Switches between the full bar and the one of the compact audio window.
    pub fn set_audio(&mut self, audio: bool) {
        if self.audio != audio {
            self.audio = audio;
            self.set_width(self.width);
        }
    }

    /// Re-lays out the widgets for a bar `width` wide.
    pub fn set_width(&mut self, width: f32) {
        self.width = width;
        let layout = if self.audio {
            compute_audio_layout(width)
        } else {
            compute_layout_with(width, self.pip, self.cast)
        };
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

    /// Topmost enabled interactive widget under the point (bar-local).
    pub fn hit(&self, x: f32, y: f32) -> Option<WidgetId> {
        self.widgets
            .iter()
            .rev()
            .find(|w| w.is_interactive() && super::layout::hit_rect(w.id, w.rect).contains(x, y))
            .map(|w| w.id)
    }

    /// Ids of the widgets Tab can reach, in order.
    pub fn focus_order(&self) -> Vec<WidgetId> {
        self.widgets
            .iter()
            .filter(|w| w.is_interactive())
            .map(|w| w.id)
            .collect()
    }

    /// Copies the playback view into the widgets. Returns true when anything visible changed.
    pub fn apply_view(&mut self, v: &BarView) -> bool {
        let before = self.widgets.clone();
        if self.cast != v.cast_available {
            self.cast = v.cast_available;
            self.set_width(self.width);
        }
        if self.view != *v {
            self.view = v.clone();
        }
        let dur = v.duration.max(0.0);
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
        set(self, WidgetId::PlayPause, &|w| {
            w.enabled = v.has_media;
            w.kind = Kind::Icon(if v.paused { Icon::Play } else { Icon::Pause });
        });
        set(self, WidgetId::Previous, &|w| w.enabled = v.has_previous);
        set(self, WidgetId::Next, &|w| w.enabled = v.has_next);
        set(self, WidgetId::Elapsed, &|w| {
            w.kind = Kind::Label {
                text: fmt_time(v.position),
                right_aligned: true,
            };
        });
        set(self, WidgetId::Total, &|w| {
            let text = if v.show_remaining && dur > 0.0 {
                format!("\u{2212}{}", fmt_time(dur - v.position))
            } else {
                fmt_time(dur)
            };
            w.enabled = v.has_media;
            w.kind = Kind::Label {
                text,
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
            w.kind = Kind::Icon(if silent {
                Icon::Mute
            } else if v.volume < 34.0 {
                Icon::VolumeLow
            } else if v.volume < 67.0 {
                Icon::VolumeMid
            } else {
                Icon::VolumeHigh
            });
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
            w.enabled = v.has_media;
            w.active = v.subtitles_on;
        });
        set(self, WidgetId::Cast, &|w| w.active = v.casting);
        set(self, WidgetId::Fullscreen, &|w| {
            w.kind = Kind::Icon(if v.fullscreen {
                Icon::Windowed
            } else {
                Icon::Fullscreen
            });
        });
        before != self.widgets
    }
}

#[cfg(test)]
mod tests;
