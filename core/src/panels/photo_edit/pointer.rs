//! The pointer over the panel.

use super::layout::{slider_grip, slider_track};
use super::sliders::Slider;
use super::{CropFrame, EditPanel, EditRequest, Grab, PartId};
use crate::image::edit::{Adjustments, Curve};

/// How near its middle the knob of a slider is taken without a jump.
const KNOB_REACH: f32 = 10.0;

/// What the pointer holds.
#[derive(Debug, Clone)]
pub(super) enum Held {
    Nothing,
    /// A part that acts when it is let go.
    Part(PartId),
    /// The original shows as long as this is held.
    Compare,
    Slider {
        id: PartId,
        slider: Slider,
        /// From the pointer to the middle of the knob.
        offset: f32,
    },
    Point {
        index: usize,
        /// The curve with the point, where it was taken.
        base: Curve,
        offset: (f32, f32),
        /// The press put it there.
        added: bool,
    },
    Frame {
        frame: Box<CropFrame>,
        grab: Grab,
        from: (f64, f64),
    },
}

/// The last click on a slider or on the graph, for the double click that may follow.
#[derive(Debug, Clone)]
pub(super) struct Click {
    id: PartId,
    /// It put a point on the curve.
    added: bool,
    /// The adjustments before it, when it changed them.
    before: Option<Adjustments>,
}

impl EditPanel {
    /// The part that takes the pointer at a point: one that can be used, and shows there.
    pub fn hit(&self, x: f32, y: f32) -> Option<PartId> {
        let layout = self.layout();
        layout
            .places
            .iter()
            .filter(|p| !p.scrolled || layout.viewport.contains(x, y))
            .find(|p| {
                let takes = if Slider::of(p.id).is_some() {
                    slider_grip(p.rect)
                } else {
                    p.rect
                };
                takes.contains(x, y)
            })
            .map(|p| p.id)
            .filter(|id| id.is_interactive() && self.enabled(*id))
    }

    /// The main button went down.
    pub fn pointer_down(&mut self, x: f32, y: f32) -> Vec<EditRequest> {
        let mut out = self.settle();
        self.last_click = None;
        self.pointer = Some((x, y));
        if !matches!(self.held, Held::Nothing) {
            return out;
        }
        self.hover = self.hit(x, y);
        let Some(id) = self.hover else {
            return out;
        };
        self.focus = id;
        self.focus_visible = false;
        if let Some(slider) = Slider::of(id) {
            let offset = self.knob(id, slider).map_or(0.0, |knob| knob - x);
            let on_knob = offset.abs() <= KNOB_REACH;
            self.held = Held::Slider {
                id,
                slider,
                offset: if on_knob { offset } else { 0.0 },
            };
            self.begin(&mut out);
            if !on_knob {
                out.extend(self.drag_slider(x));
            }
            return out;
        }
        match id {
            PartId::Graph => self.grab_point(x, y, &mut out),
            PartId::Compare => {
                self.held = Held::Compare;
                self.compare(true, &mut out);
            }
            _ => self.held = Held::Part(id),
        }
        out
    }

    /// The pointer moved. While the button is held the moves outside the panel come here too.
    pub fn pointer_move(&mut self, x: f32, y: f32) -> Vec<EditRequest> {
        self.pointer = Some((x, y));
        match self.held {
            Held::Slider { .. } => self.drag_slider(x),
            Held::Point { .. } => self.drag_point(x, y),
            Held::Nothing | Held::Part(_) | Held::Compare => {
                self.hover = self.hit(x, y);
                Vec::new()
            }
            Held::Frame { .. } => Vec::new(),
        }
    }

    /// The main button came up.
    pub fn pointer_up(&mut self, x: f32, y: f32) -> Vec<EditRequest> {
        self.pointer = Some((x, y));
        let pressed = match &self.held {
            Held::Frame { .. } => return Vec::new(),
            Held::Part(id) => Some(*id),
            _ => None,
        };
        let mut out = self.release();
        self.hover = self.hit(x, y);
        if let Some(id) = pressed.filter(|id| self.hover == Some(*id)) {
            out.extend(self.activate(id));
            self.hover = self.hit(x, y);
        }
        out
    }

    /// The second press of a double click, in place of [`EditPanel::pointer_down`]; the button that comes up is
    /// reported as always. A slider goes back to its neutral value and a point of the curve is removed, each in
    /// one step with what the first click did.
    pub fn double_click(&mut self, x: f32, y: f32) -> Vec<EditRequest> {
        let id = self.hit(x, y);
        let click = self.last_click.take().filter(|c| Some(c.id) == id);
        if let Some(slider) = id.and_then(Slider::of) {
            let mut out = self.settle();
            self.take_back(click, &mut out);
            out.extend(self.set_slider(slider, slider.scale().neutral));
            return out;
        }
        if id == Some(PartId::Graph) {
            if click.as_ref().is_some_and(|c| c.added) {
                return self.settle();
            }
            if let Some(index) = self.point_near(x, y) {
                let mut out = self.settle();
                self.take_back(click, &mut out);
                self.point = Some(index);
                out.extend(self.remove_point());
                return out;
            }
        }
        self.pointer_down(x, y)
    }

    /// The pointer left the panel.
    pub fn pointer_leave(&mut self) {
        self.pointer = None;
        self.hover = None;
    }

    /// The system took the pointer away in the middle of a press: what was dragged stays as it is, and a button
    /// does nothing.
    pub fn pointer_cancel(&mut self) -> Vec<EditRequest> {
        let out = self.release();
        self.last_click = None;
        out
    }

    /// Lets go of what is held.
    pub(super) fn release(&mut self) -> Vec<EditRequest> {
        let mut out = Vec::new();
        let (id, added) = match std::mem::replace(&mut self.held, Held::Nothing) {
            Held::Nothing | Held::Part(_) => return out,
            Held::Compare => {
                self.compare(false, &mut out);
                return out;
            }
            Held::Slider { id, .. } => (id, false),
            Held::Point { added, .. } => (PartId::Graph, added),
            Held::Frame { .. } => (PartId::CropFrame, false),
        };
        let before = self
            .gesture
            .take()
            .filter(|before| *before != self.state.adjustments);
        out.push(EditRequest::Commit);
        self.last_click = Some(Click { id, added, before });
        self.keep_valid();
        out
    }

    /// Undoes what the first click of a double click changed.
    fn take_back(&mut self, click: Option<Click>, out: &mut Vec<EditRequest>) {
        if let Some(before) = click.and_then(|c| c.before) {
            self.state.adjustments = before;
            out.push(EditRequest::Undo);
        }
    }

    /// The middle of the knob of a slider.
    fn knob(&self, id: PartId, slider: Slider) -> Option<f32> {
        let track = slider_track(self.layout().place(id)?.rect);
        let at = slider.scale().fraction(slider.get(&self.state.adjustments));
        Some(track.x + track.w * at as f32)
    }

    fn drag_slider(&mut self, x: f32) -> Vec<EditRequest> {
        let mut out = Vec::new();
        let Held::Slider { id, slider, offset } = self.held else {
            return out;
        };
        let Some(track) = self.layout().place(id).map(|p| slider_track(p.rect)) else {
            return out;
        };
        let fraction = f64::from((x + offset - track.x) / track.w);
        if fraction.is_finite() {
            let a = self.with_slider(slider, slider.scale().value_at(fraction));
            self.apply(a, &mut out);
        }
        out
    }
}
