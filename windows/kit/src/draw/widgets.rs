//! Widget model of the retained-mode UI layer: plain data plus hit testing and the geometry of
//! sliders. The player draws these widgets in its bottom bar and empty state.

use crate::draw::icons::Icon;
use crate::util::Rect;

/// Identifies a control; also names it for the input and (later) accessibility layers.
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
    /// Image mode: toggles fit / actual size.
    Zoom,
    /// Image mode: rotates 90 degrees clockwise.
    Rotate,
    /// Image mode: starts or stops the slideshow.
    /// Image mode: plays or stops the motion of a photo (shown only when it has one).
    Motion,
    Slideshow,
    /// Image mode: opens or closes the information panel of the picture.
    Info,
    /// Model mode: back to the first view.
    ResetView,
    /// Model mode: turns the model by itself.
    Turntable,
    /// Model mode: draws the edges instead of the faces.
    Wireframe,
    Settings,
    Pip,
    /// Opens the list of TVs (shown only when one is known).
    Cast,
    Fullscreen,
    OpenFile,
    Recent(u8),
    /// Picture-in-Picture only: back to the normal window.
    Restore,
    /// Picture-in-Picture only: close the player.
    Close,
    /// The button that skips an intro, recap or credits chapter (or undoes the automatic skip).
    Skip,
    /// Plays the next episode.
    NextPlay,
}

impl WidgetId {
    pub fn is_empty_state(self) -> bool {
        matches!(self, Self::OpenFile | Self::Recent(_))
    }

    /// The buttons of the prompts over the video (skip, next episode).
    pub fn is_prompt(self) -> bool {
        matches!(self, Self::Skip | Self::NextPlay)
    }
}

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

    /// Area that reacts to the pointer; sliders get a taller target than their track.
    pub fn hit_rect(&self, slider_hit_h: f32) -> Rect {
        match self.kind {
            Kind::Slider(_) => {
                let (_, cy) = self.rect.center();
                Rect::new(
                    self.rect.x - 6.0,
                    cy - slider_hit_h / 2.0,
                    self.rect.w + 12.0,
                    slider_hit_h,
                )
            }
            _ => self.rect,
        }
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

    /// Maps a panel-local x to 0..1 along a slider track.
    pub fn fraction_at(&self, x: f32) -> f32 {
        if self.rect.w <= 0.0 {
            0.0
        } else {
            ((x - self.rect.x) / self.rect.w).clamp(0.0, 1.0)
        }
    }
}

/// Topmost enabled interactive widget under the point (panel-local dip).
pub fn hit_test(widgets: &[Widget], x: f32, y: f32, slider_hit_h: f32) -> Option<WidgetId> {
    widgets
        .iter()
        .rev()
        .find(|w| w.is_interactive() && w.hit_rect(slider_hit_h).contains(x, y))
        .map(|w| w.id)
}

/// Segments of a slider track split at chapter ticks, as `(start, end)` fractions.
/// Ticks outside (0, 1) and duplicates are ignored.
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
