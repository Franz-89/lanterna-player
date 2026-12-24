//! The graph of the curves: the bars of the histogram, the drawn curves, and the points under the pointer.

use std::sync::Arc;

use super::pointer::Held;
use super::{Channel, DrawnCurve, EditPanel, EditRequest, Graph, PartId, layout};
use crate::controls::Rect;
use crate::image::edit::Histogram;

/// Bars of the histogram, each for two of its values.
const BARS: usize = 128;
/// Pieces a drawn curve is made of.
const CURVE_STEPS: usize = 96;
/// How near the pointer takes hold of a point.
const POINT_REACH: f32 = 12.0;
/// How far out of the graph a point is dragged to remove it.
const REMOVE_BEYOND: f32 = 24.0;

/// The bars of every channel. The counts at the very ends, where clipped values pile up, do not set the height.
pub(super) fn bars(histogram: Option<&Histogram>) -> [Arc<[f32]>; 4] {
    Channel::ALL.map(|channel| {
        let Some(histogram) = histogram else {
            return Arc::from([]);
        };
        // All the channels together show the luma.
        let bins = match channel {
            Channel::All => &histogram.bins[3],
            Channel::Red => &histogram.bins[0],
            Channel::Green => &histogram.bins[1],
            Channel::Blue => &histogram.bins[2],
        };
        let counts: Vec<f64> = bins
            .chunks(bins.len() / BARS)
            .map(|values| values.iter().map(|&n| f64::from(n)).sum())
            .collect();
        let highest = |counts: &[f64]| counts.iter().copied().fold(0.0, f64::max);
        let inner = highest(&counts[1..counts.len() - 1]);
        let peak = if inner > 0.0 { inner } else { highest(&counts) };
        counts
            .iter()
            .map(|n| (n / peak.max(1.0)).min(1.0) as f32)
            .collect()
    })
}

/// A point of the panel in the graph: 0 to 1 across and up.
fn in_plot(plot: Rect, x: f32, y: f32) -> (f32, f32) {
    ((x - plot.x) / plot.w, 1.0 - (y - plot.y) / plot.h)
}

impl EditPanel {
    pub(super) fn graph(&self, part: Rect) -> Graph {
        let mut channels: Vec<usize> = (0..Channel::ALL.len())
            .filter(|i| {
                Channel::ALL[*i] != self.channel && !self.curve(Channel::ALL[*i]).is_identity()
            })
            .collect();
        let edited = self.channel as usize;
        channels.push(edited);
        Graph {
            plot: layout::graph_plot(part),
            curves: channels
                .into_iter()
                .map(|i| DrawnCurve {
                    channel: Channel::ALL[i],
                    line: self.curve(Channel::ALL[i]).sampled(CURVE_STEPS),
                })
                .collect(),
            histogram: Arc::clone(&self.bars[edited]),
            points: self.curve(self.channel).points.clone(),
            selected: self.point,
        }
    }

    fn plot(&self) -> Option<Rect> {
        let place = self.layout().place(PartId::Graph)?.rect;
        Some(layout::graph_plot(place))
    }

    /// The point of the curve under the pointer.
    pub(super) fn point_near(&self, x: f32, y: f32) -> Option<usize> {
        let plot = self.plot()?;
        self.curve(self.channel)
            .points
            .iter()
            .map(|p| (plot.x + p.0 * plot.w - x).hypot(plot.y + (1.0 - p.1) * plot.h - y))
            .enumerate()
            .filter(|(_, away)| *away <= POINT_REACH)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// The pointer went down in the graph: on a point, or where a new one goes.
    pub(super) fn grab_point(&mut self, x: f32, y: f32, out: &mut Vec<EditRequest>) {
        let Some(plot) = self.plot() else {
            return;
        };
        let curve = self.curve(self.channel).clone();
        let (px, py) = in_plot(plot, x, y);
        if let Some(index) = self.point_near(x, y) {
            let (cx, cy) = curve.points[index];
            self.point = Some(index);
            self.begin(out);
            self.held = Held::Point {
                index,
                base: curve,
                offset: (cx - px, cy - py),
                added: false,
            };
        } else if let Some((curve, index)) = curve.with_point(px, py) {
            self.point = Some(index);
            self.begin(out);
            self.apply(self.with_curve(curve.clone()), out);
            self.held = Held::Point {
                index,
                base: curve,
                offset: (0.0, 0.0),
                added: true,
            };
        } else {
            self.point = None;
        }
    }

    pub(super) fn drag_point(&mut self, x: f32, y: f32) -> Vec<EditRequest> {
        let mut out = Vec::new();
        let (
            Some(plot),
            Held::Point {
                index,
                base,
                offset,
                ..
            },
        ) = (self.plot(), &self.held)
        else {
            return out;
        };
        let beyond = !plot.inflate(REMOVE_BEYOND, REMOVE_BEYOND).contains(x, y);
        let (point, curve) = match base.without_point(*index).filter(|_| beyond) {
            Some(without) => (None, without),
            None => {
                let (px, py) = in_plot(plot, x, y);
                let moved = base.with_point_at(*index, px + offset.0, py + offset.1);
                (Some(*index), moved)
            }
        };
        self.point = point;
        self.apply(self.with_curve(curve), &mut out);
        out
    }

    /// Takes the selected point away, as one step. The ends stay.
    pub(super) fn remove_point(&mut self) -> Vec<EditRequest> {
        let without = self
            .point
            .and_then(|index| self.curve(self.channel).without_point(index));
        match without {
            Some(curve) => {
                self.point = None;
                self.step(self.with_curve(curve))
            }
            None => Vec::new(),
        }
    }
}
