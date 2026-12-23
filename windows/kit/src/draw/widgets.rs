//! Widget model of the retained-mode UI layer: plain data plus hit testing. The player draws these widgets in its bottom bar and empty state.

use crate::draw::icons::Icon;
use crate::util::Rect;

pub use lanterna_core::controls::{WidgetId, track_segments};

#[derive(Debug, Clone, PartialEq)]
pub struct Slider {
    /// Position of the knob, 0..1.
    pub value: f32,
    /// Buffered extent, 0..1 (seek slider only).
    pub buffered: f32,
    /// An A marker and optional B endpoint, both in 0..1.
    pub loop_points: Option<(f32, Option<f32>)>,
    /// Chapter boundaries, 0..1 ascending.
    pub ticks: Vec<f32>,
    pub track_h: f32,
    pub track_hover_h: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    IconButton { icon: Icon, size: f32 },
    TextButton { label: &'static str },
    Label { text: String, right_aligned: bool },
    Slider(Slider),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Widget {
    pub id: WidgetId,
    pub kind: Kind,
    /// Panel-local rectangle in dip.
    pub rect: Rect,
    pub enabled: bool,
    pub visible: bool,
    /// Pointer is over the widget.
    pub hot: bool,
    pub pressed: bool,
    /// Keyboard focus is shown as a ring.
    pub focused: bool,
    /// Animated hover amount 0..1.
    pub hover_t: f32,
    /// Draw a "toggled on" look (e.g. subtitles shown).
    pub active: bool,
    /// Labels only: reacts to clicks (the total time toggles remaining time).
    pub clickable: bool,
}

impl Widget {
    pub fn new(id: WidgetId, kind: Kind) -> Widget {
        Widget {
            id,
            kind,
            rect: Rect::default(),
            enabled: true,
            visible: true,
            hot: false,
            pressed: false,
            focused: false,
            hover_t: 0.0,
            active: false,
            clickable: false,
        }
    }

    /// Hover lives on its own visual. Only compare pixels in the base layer.
    pub fn same_paint(&self, other: &Self) -> bool {
        self.id == other.id
            && self.visible == other.visible
            && (!self.visible
                || (self.rect == other.rect
                    && self.kind == other.kind
                    && self.enabled == other.enabled
                    && self.pressed == other.pressed
                    && self.focused == other.focused
                    && self.active == other.active))
    }

    pub fn is_interactive(&self) -> bool {
        self.visible && self.enabled && (!matches!(self.kind, Kind::Label { .. }) || self.clickable)
    }

    pub fn slider_mut(&mut self) -> Option<&mut Slider> {
        match &mut self.kind {
            Kind::Slider(s) => Some(s),
            _ => None,
        }
    }
}

/// Topmost enabled interactive widget under the point (panel-local dip), for a panel without sliders.
pub fn hit_test(widgets: &[Widget], x: f32, y: f32) -> Option<WidgetId> {
    widgets
        .iter()
        .rev()
        .find(|w| w.is_interactive() && w.rect.contains(x, y))
        .map(|w| w.id)
}

#[cfg(feature = "test-support")]
impl Widget {
    pub fn slider(&self) -> Option<&Slider> {
        match &self.kind {
            Kind::Slider(s) => Some(s),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
