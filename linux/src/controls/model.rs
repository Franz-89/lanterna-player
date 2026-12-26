//! What the controls show: the bar's widgets and how a playback view fills them. Their layout is
//! core's. No GTK in here.

use super::layout::{BarMode, Rect, WidgetId};
use crate::draw::icons::Icon;
use crate::i18n;
use crate::input::text_of;
use crate::platform::util::fmt_bar_time;
use crate::series::prompts::Prompt;
use lanterna_core::controls::{
    BarFacts, BarLayout, LayoutParams, bar_layout, nearest_usable, place_prompts, rough_time_width,
    time_width, widest_times,
};
use lanterna_core::media::profile::BarSet;
use lanterna_core::{VOLUME_MAX, VOLUME_NORMAL};

pub use lanterna_core::library::playlist::AbLoop;

mod view;

/// Where 100 % is on the local volume slider: the mark that splits its track.
const NORMAL_FRACTION: f32 = (VOLUME_NORMAL / VOLUME_MAX) as f32;

/// The buttons above the bar, in the order they are visited.
const PROMPTS: [WidgetId; 2] = [WidgetId::Skip, WidgetId::NextPlay];

/// What the bar shows; built by the controls from the playback state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BarView {
    /// What the controls depend on.
    pub facts: BarFacts,
    pub position: f64,
    pub duration: f64,
    pub buffered: f64,
    pub volume: f64,
    /// The sound goes undecoded to a receiver: only it sets the volume.
    pub passthrough: bool,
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
        self.visible && self.enabled && (!self.id.is_time() || self.clickable)
    }

    pub fn slider(&self) -> Option<&Slider> {
        match &self.kind {
            Kind::Slider(s) => Some(s),
            _ => None,
        }
    }
}

pub struct Bar {
    pub widgets: Vec<Widget>,
    /// Picture-in-Picture: the compact bar with restore, play / pause and close.
    pub pip: bool,
    /// Which set of controls the bar shows when it is not the Picture-in-Picture one: the `bar` of the
    /// profile of the open file, as far as the window is that layout.
    set: BarSet,
    /// Where the shown controls are, and what that was computed from.
    layout: BarLayout,
    params: LayoutParams,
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
        let icon = |icon: Icon, size: f32| Kind::Icon { icon, size };
        let label = || Kind::Label {
            text: String::new(),
            right_aligned: false,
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
                ..Widget::new(WidgetId::Elapsed, label())
            },
            Widget::new(WidgetId::Seek, slider(SEEK_TRACK_H, SEEK_TRACK_HOVER_H)),
            Widget {
                clickable: true,
                ..Widget::new(WidgetId::Total, label())
            },
            Widget::new(
                WidgetId::Transcript,
                icon(Icon::Transcript, PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Subtitles,
                icon(Icon::ClosedCaption, PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::Zoom, icon(Icon::ZoomIn, PANEL_ICON_SIZE)),
            Widget::new(WidgetId::Rotate, icon(Icon::RotateRight, PANEL_ICON_SIZE)),
            Widget::new(
                WidgetId::Edit,
                icon(crate::panels::photo_edit::icons::BAR_ICON, PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Motion,
                icon(Icon::MotionPhotosOn, PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::Slideshow, icon(Icon::Slideshow, PANEL_ICON_SIZE)),
            Widget::new(WidgetId::Info, icon(Icon::Info, PANEL_ICON_SIZE)),
            Widget::new(
                WidgetId::ResetView,
                icon(Icon::CenterFocusStrong, PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::Turntable, icon(Icon::Rotation3d, PANEL_ICON_SIZE)),
            Widget::new(
                WidgetId::Wireframe,
                icon(Icon::DeployedCode, PANEL_ICON_SIZE),
            ),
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
            pip: false,
            set: BarSet::Timeline,
            layout: BarLayout::default(),
            params: LayoutParams::default(),
            view: BarView::default(),
        };
        bar.relayout();
        bar
    }

    /// The width the bar has: all it may take, except for the picture bar without a timeline, which
    /// is as wide as its controls.
    pub fn width(&self) -> f32 {
        self.layout.width
    }

    pub fn widget(&self, id: WidgetId) -> Option<&Widget> {
        self.widgets.iter().find(|w| w.id == id)
    }

    pub fn widget_mut(&mut self, id: WidgetId) -> Option<&mut Widget> {
        self.widgets.iter_mut().find(|w| w.id == id)
    }

    /// The mode the bar is laid out in: Picture-in-Picture, or the set of the open file.
    pub fn mode(&self) -> BarMode {
        if self.pip {
            BarMode::Pip
        } else {
            BarMode::of(self.set, true)
        }
    }

    /// Switches between the full bar and the compact one of Picture-in-Picture.
    pub fn set_pip(&mut self, pip: bool) {
        if self.pip != pip {
            self.pip = pip;
            self.relayout();
        }
    }

    /// Switches to the set of controls of the open file (the timeline bar, the compact window's bar
    /// or the picture bar). Returns true when it changed.
    pub fn set_bar(&mut self, set: BarSet) -> bool {
        if self.set == set {
            return false;
        }
        self.set = set;
        self.relayout();
        true
    }

    /// How far the volume slider has opened, 0..1.
    pub fn volume_expand_t(&self) -> f32 {
        self.params.volume_open
    }

    /// Opens the volume slider to `t` (0..1). Returns true when the layout changed.
    pub fn set_volume_expand(&mut self, t: f32) -> bool {
        let t = t.clamp(0.0, 1.0);
        let shown = self.params.volume_open;
        let endpoint = (t == 0.0 || t == 1.0) && shown != t;
        if !endpoint && (shown - t).abs() < 1e-4 {
            return false;
        }
        self.params.volume_open = t;
        self.relayout();
        true
    }

    /// Re-lays out the widgets for a bar that may be `width` wide.
    pub fn set_width(&mut self, width: f32) {
        self.params.width = width;
        self.relayout();
    }

    /// The most the bar may take, whatever width its controls leave it.
    pub fn max_width(&self) -> f32 {
        self.params.width
    }

    /// What the row is computed from, with the facts of the view and the present mode.
    fn wanted_params(&self) -> LayoutParams {
        let p = &self.params;
        self.view.facts.layout_params(
            self.mode(),
            p.width,
            p.volume_open,
            (p.elapsed_w, p.total_w),
        )
    }

    fn relayout(&mut self) {
        self.params = self.wanted_params();
        self.layout = bar_layout(&self.params);
        for w in &mut self.widgets {
            if matches!(w.kind, Kind::Prompt(_)) {
                continue;
            }
            let rect = self.layout.rect(w.id);
            w.visible = rect.is_some();
            w.rect = rect.unwrap_or(w.rect);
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

    /// Puts the buttons that are offered above the bar.
    fn place_prompts(&mut self) {
        let bar = Rect::new(0.0, 0.0, self.width(), self.mode().height());
        // The window is never so low that they would not fit above the bar.
        let (skip, next) = place_prompts(
            self.prompt(WidgetId::Skip).map(Prompt::text),
            self.prompt(WidgetId::NextPlay).map(Prompt::text),
            bar,
            f32::INFINITY,
        );
        for (id, placed) in [(WidgetId::Skip, skip), (WidgetId::NextPlay, next)] {
            if let Some(w) = self.widget_mut(id) {
                w.visible = placed.is_some_and(|p| p.shown);
                w.rect = placed.map_or(w.rect, |p| p.rect);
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

    /// The control or the button above the bar that takes a click at the point (bar-local).
    pub fn hit(&self, x: f32, y: f32) -> Option<WidgetId> {
        self.prompt_hit(x, y)
            .or_else(|| self.layout.hit(x, y, |id| self.can_focus(id)))
    }

    /// A shown control that is disabled under the point (bar-local): it has a tooltip too, which
    /// says why it does nothing.
    pub fn disabled_hit(&self, x: f32, y: f32) -> Option<WidgetId> {
        self.layout
            .hit_disabled(x, y, |id| self.widget(id).is_some_and(|w| !w.enabled))
    }

    /// True when the pointer sits on the speaker button, the open slider, or the gap between them
    /// while the volume slider is open.
    pub fn is_in_volume_zone(&self, x: f32, y: f32) -> bool {
        self.layout.on_volume(x, y)
    }

    /// Ids of the widgets Tab can reach, in visual order. The buttons above the bar come after the
    /// bar itself: skip first, then next episode.
    pub fn focus_order(&self) -> Vec<WidgetId> {
        let mut order = self.layout.focus_order(|id| self.can_focus(id));
        order.extend(PROMPTS.into_iter().filter(|id| self.can_focus(*id)));
        order
    }

    /// Whether Tab can reach `id` now: it is shown and enabled.
    pub fn can_focus(&self, id: WidgetId) -> bool {
        self.widget(id).is_some_and(Widget::is_interactive)
    }

    /// `id` if it can be reached now, otherwise the nearest control that can, in the bar's order
    /// (the one before it on a tie).
    pub fn nearest_interactive(&self, id: WidgetId) -> Option<WidgetId> {
        let order: Vec<WidgetId> = self.widgets.iter().map(|w| w.id).collect();
        nearest_usable(&order, id, |other| self.can_focus(other))
    }

    /// The widgets screen readers list: the bar in visual order, then the buttons above it. The
    /// volume slider is always among them, right after the speaker, even while it is closed (then it
    /// has no width).
    pub fn a11y_widgets(&self) -> Vec<Widget> {
        let speaker = self.layout.rect(WidgetId::Mute).unwrap_or_default();
        let mut order = self.layout.reading_order();
        order.extend(PROMPTS);
        order
            .into_iter()
            .filter_map(|id| self.widget(id))
            .filter(|w| w.visible || w.id == WidgetId::Volume)
            .map(|w| {
                let mut w = w.clone();
                if !w.visible {
                    w.visible = true;
                    w.rect = Rect::new(speaker.right(), speaker.center().1 - 2.0, 0.0, 4.0);
                }
                w
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
