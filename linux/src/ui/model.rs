//! What the controls show: the bar's widgets and how a playback view fills them (mirrors
//! windows/src/ui/bottom_bar.rs `BarView` / `apply_view`). No GTK in here.

use super::layout::{Rect, Shape, WidgetId, compute_audio_layout, compute_layout_with, shape_of};
use crate::util::fmt_time;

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
    pub fn menu_key(self) -> crate::strings::Key {
        match self {
            AbLoop::Off => crate::strings::Key::MenuRepeatAb,
            AbLoop::Point(_) => crate::strings::Key::MenuSetPointB,
            AbLoop::Range(_, _) => crate::strings::Key::MenuClearAb,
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
mod tests {
    use super::*;

    #[test]
    fn the_cast_button_shows_only_with_a_tv_and_lights_up_while_casting() {
        let mut bar = Bar::new();
        bar.set_width(900.0);
        assert!(!bar.widget(WidgetId::Cast).unwrap().visible, "no TV known");
        let mut v = BarView {
            has_media: true,
            duration: 60.0,
            cast_available: true,
            ..BarView::default()
        };
        assert!(bar.apply_view(&v));
        assert!(bar.widget(WidgetId::Cast).unwrap().visible);
        assert!(!bar.widget(WidgetId::Cast).unwrap().active);
        assert!(bar.focus_order().contains(&WidgetId::Cast));
        v.casting = true;
        assert!(bar.apply_view(&v));
        assert!(bar.widget(WidgetId::Cast).unwrap().active);
        bar.set_width(840.0);
        assert!(
            bar.widget(WidgetId::Cast).unwrap().visible,
            "a resize keeps it"
        );
        v.cast_available = false;
        v.casting = false;
        assert!(bar.apply_view(&v));
        assert!(!bar.widget(WidgetId::Cast).unwrap().visible);
        assert!(!bar.focus_order().contains(&WidgetId::Cast));
    }

    #[test]
    fn compact_bar_drops_the_volume_slider() {
        let mut bar = Bar::new();
        bar.set_width(600.0);
        assert!(!bar.widget(WidgetId::Volume).unwrap().visible);
        bar.set_width(900.0);
        assert!(bar.widget(WidgetId::Volume).unwrap().visible);
    }

    #[test]
    fn pip_bar_shows_only_restore_play_and_close() {
        let mut bar = Bar::new();
        bar.set_width(240.0);
        bar.set_pip(true);
        let visible: Vec<_> = bar
            .widgets
            .iter()
            .filter(|w| w.visible)
            .map(|w| w.id)
            .collect();
        assert_eq!(
            visible,
            vec![WidgetId::PlayPause, WidgetId::Restore, WidgetId::Close]
        );
        // Back to the full bar: the compact buttons go and the rest returns.
        bar.set_pip(false);
        assert!(!bar.widget(WidgetId::Restore).unwrap().visible);
        assert!(bar.widget(WidgetId::Fullscreen).unwrap().visible);
    }

    #[test]
    fn ab_repeat_sets_points_then_clears() {
        let a = AbLoop::Off.advance(83.0);
        assert_eq!(a, AbLoop::Point(83.0));
        assert_eq!(a.range(), None);
        let active = a.advance(130.0);
        assert_eq!(active.range(), Some((83.0, 130.0)));
        assert_eq!(active.advance(90.0), AbLoop::Off);
    }

    #[test]
    fn ab_repeat_accepts_reverse_points_and_ignores_empty_ranges() {
        let a = AbLoop::Point(9.0);
        assert_eq!(a.advance(4.0), AbLoop::Range(4.0, 9.0));
        assert_eq!(a.advance(9.0), a);
        assert_eq!(a.advance(f64::NAN), a);
        assert_eq!(AbLoop::Off.advance(-1.0), AbLoop::Off);
    }

    #[test]
    fn ab_menu_label_follows_the_next_press() {
        use crate::strings::Key;
        assert_eq!(AbLoop::Off.menu_key(), Key::MenuRepeatAb);
        assert_eq!(AbLoop::Point(1.0).menu_key(), Key::MenuSetPointB);
        assert_eq!(AbLoop::Range(1.0, 2.0).menu_key(), Key::MenuClearAb);
    }

    #[test]
    fn seek_track_shows_the_pending_marker_and_the_completed_range() {
        let mut bar = Bar::new();
        let mut view = BarView {
            duration: 100.0,
            has_media: true,
            ab_loop: AbLoop::Point(25.0),
            ..BarView::default()
        };
        let points = |b: &Bar| {
            b.widget(WidgetId::Seek)
                .unwrap()
                .slider()
                .unwrap()
                .loop_points
        };
        assert!(bar.apply_view(&view));
        assert_eq!(points(&bar), Some((0.25, None)));
        view.ab_loop = AbLoop::Range(25.0, 75.0);
        assert!(bar.apply_view(&view));
        assert_eq!(points(&bar), Some((0.25, Some(0.75))));
        view.ab_loop = AbLoop::Off;
        assert!(bar.apply_view(&view));
        assert_eq!(points(&bar), None);
    }

    #[test]
    fn view_drives_widgets_and_reports_changes() {
        let mut bar = Bar::new();
        let mut v = BarView {
            has_media: true,
            position: 30.0,
            duration: 120.0,
            buffered: 60.0,
            paused: false,
            volume: 100.0,
            has_next: true,
            chapters: vec![0.0, 60.0],
            ..BarView::default()
        };
        assert!(bar.apply_view(&v));
        assert!(!bar.apply_view(&v), "the same view changes nothing");
        let seek = bar.widget(WidgetId::Seek).unwrap().slider().unwrap();
        assert_eq!((seek.value, seek.buffered), (0.25, 0.5));
        assert_eq!(seek.ticks, vec![0.0, 0.5]);
        assert!(!bar.widget(WidgetId::Previous).unwrap().enabled);
        assert!(bar.widget(WidgetId::Next).unwrap().enabled);
        assert_eq!(
            bar.widget(WidgetId::PlayPause).unwrap().kind,
            Kind::Icon(Icon::Pause)
        );
        v.paused = true;
        v.show_remaining = true;
        assert!(bar.apply_view(&v));
        assert_eq!(
            bar.widget(WidgetId::PlayPause).unwrap().kind,
            Kind::Icon(Icon::Play)
        );
        match &bar.widget(WidgetId::Total).unwrap().kind {
            Kind::Label { text, .. } => assert_eq!(text, "\u{2212}01:30"),
            k => panic!("unexpected {k:?}"),
        }
        v.muted = true;
        bar.apply_view(&v);
        assert_eq!(
            bar.widget(WidgetId::Mute).unwrap().kind,
            Kind::Icon(Icon::Mute)
        );
        assert_eq!(
            bar.widget(WidgetId::Volume)
                .unwrap()
                .slider()
                .unwrap()
                .value,
            0.0
        );
    }

    #[test]
    fn hit_testing_picks_enabled_interactive_widgets_only() {
        let mut bar = Bar::new();
        bar.apply_view(&BarView {
            has_media: true,
            duration: 100.0,
            has_next: true,
            ..BarView::default()
        });
        let play = bar.widget(WidgetId::PlayPause).unwrap().rect;
        let (px, py) = play.center();
        assert_eq!(bar.hit(px, py), Some(WidgetId::PlayPause));
        let prev = bar.widget(WidgetId::Previous).unwrap().rect;
        assert_eq!(
            bar.hit(prev.center().0, prev.center().1),
            None,
            "previous is disabled"
        );
        let elapsed = bar.widget(WidgetId::Elapsed).unwrap().rect;
        assert_eq!(
            bar.hit(elapsed.center().0, elapsed.center().1),
            None,
            "the elapsed label is inert"
        );
        let total = bar.widget(WidgetId::Total).unwrap().rect;
        assert_eq!(
            bar.hit(total.center().0, total.center().1),
            Some(WidgetId::Total)
        );
    }

    #[test]
    fn no_duration_disables_seeking() {
        let mut bar = Bar::new();
        bar.apply_view(&BarView {
            has_media: true,
            duration: 0.0,
            ..BarView::default()
        });
        assert!(!bar.widget(WidgetId::Seek).unwrap().enabled);
        let r = bar.widget(WidgetId::Seek).unwrap().rect;
        assert_eq!(bar.hit(r.center().0, r.center().1), None);
    }

    #[test]
    fn audio_bar_shows_the_player_controls_only() {
        let mut bar = Bar::new();
        bar.set_audio(true);
        bar.set_width(264.0);
        for id in [
            WidgetId::Previous,
            WidgetId::PlayPause,
            WidgetId::Next,
            WidgetId::Elapsed,
            WidgetId::Seek,
            WidgetId::Total,
            WidgetId::Mute,
            WidgetId::Volume,
        ] {
            assert!(bar.widget(id).unwrap().visible, "{id:?}");
        }
        for id in [
            WidgetId::Subtitles,
            WidgetId::Fullscreen,
            WidgetId::Restore,
            WidgetId::Close,
        ] {
            assert!(!bar.widget(id).unwrap().visible, "{id:?}");
        }
        bar.set_audio(false);
        bar.set_width(900.0);
        assert!(bar.widget(WidgetId::Fullscreen).unwrap().visible);
    }
}
