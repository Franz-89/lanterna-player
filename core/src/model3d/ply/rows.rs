//! The vertex element of a PLY, read as triangle-mesh vertices or as the points of a cloud: one
//! walk over the text lines or the binary rows for both, on all cores above `CHUNK` rows.

use super::{
    AsciiLine, Binary, CHUNK, Element, Extra, ModelError, Source, Tokens, Vertex, VertexPlan,
    line_of, lines, malformed, read_vertex,
};
use crate::model3d::Point;

/// What one row becomes.
pub(super) trait Row: Sync {
    type Out: Send;
    fn read<S: Source>(&self, s: &mut S) -> Option<Self::Out>;
}

pub(super) struct Vertices<'a> {
    pub element: &'a Element,
    pub plan: &'a VertexPlan,
}

impl Row for Vertices<'_> {
    type Out = Vertex;
    fn read<S: Source>(&self, s: &mut S) -> Option<Vertex> {
        read_vertex(s, self.element, self.plan, &mut Extra::default())
    }
}

/// Points of a cloud. A Gaussian splat becomes a plain point: its colour is the zeroth spherical
/// harmonic, and the ones that are nearly transparent have their position made NaN (a point that
/// is not finite is left out when the rows are collected).
pub(super) struct Points<'a> {
    pub element: &'a Element,
    pub plan: &'a VertexPlan,
}

/// Splats below this opacity are dropped: they only blur the picture.
const MIN_OPACITY: f32 = 0.1;
const SH_C0: f32 = 0.282_094_8;

impl Row for Points<'_> {
    type Out = Point;
    fn read<S: Source>(&self, s: &mut S) -> Option<Point> {
        let mut extra = Extra::default();
        let v = read_vertex(s, self.element, self.plan, &mut extra)?;
        if !self.plan.splat {
            let normal = self.plan.has_normals.then_some(v.normal);
            return Some(Point::new(v.position, v.color, normal));
        }
        let mut position = v.position;
        if 1.0 / (1.0 + (-extra.opacity).exp()) < MIN_OPACITY {
            position = [f32::NAN; 3];
        }
        let byte = |dc: f32| ((0.5 + SH_C0 * dc).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let color = [byte(extra.dc[0]), byte(extra.dc[1]), byte(extra.dc[2]), 255];
        Some(Point::new(position, color, None))
    }
}

/// Every row of the element, in chunks of `CHUNK` rows (in file order).
pub(super) fn read_rows<R: Row>(
    row: &R,
    element: &Element,
    bytes: &[u8],
    bin: &mut Binary,
    ascii_pos: &mut usize,
    ascii: bool,
    parallel: bool,
) -> Result<Vec<Vec<R::Out>>, ModelError> {
    let truncated = || malformed(format!("the file ends inside element {}", element.name));
    let chunks = if ascii {
        let (ranges, next) = lines(bytes, *ascii_pos, element.count).ok_or_else(truncated)?;
        *ascii_pos = next;
        super::par_map(element.count.div_ceil(CHUNK), parallel, |c| {
            ranges[c * CHUNK..((c + 1) * CHUNK).min(ranges.len())]
                .iter()
                .map(|&(a, b)| {
                    row.read(&mut AsciiLine(Tokens::new(&bytes[a..b])))
                        .ok_or_else(|| {
                            malformed(format!("bad vertex on line {}", line_of(bytes, a)))
                        })
                })
                .collect::<Result<Vec<_>, _>>()
        })
    } else if let Some(stride) = element.stride() {
        let end = element
            .count
            .checked_mul(stride)
            .and_then(|n| n.checked_add(bin.pos))
            .filter(|&e| e <= bytes.len())
            .ok_or_else(truncated)?;
        let (base, big) = (bin.pos, bin.big);
        bin.pos = end;
        super::par_map(element.count.div_ceil(CHUNK), parallel, |c| {
            (c * CHUNK..((c + 1) * CHUNK).min(element.count))
                .map(|i| {
                    let mut s = Binary {
                        data: &bytes[base + i * stride..base + (i + 1) * stride],
                        pos: 0,
                        big,
                    };
                    row.read(&mut s)
                        .ok_or_else(|| malformed(format!("bad vertex {i}")))
                })
                .collect::<Result<Vec<_>, _>>()
        })
    } else {
        let mut all = Vec::with_capacity(element.count.min(bytes.len()));
        for _ in 0..element.count {
            all.push(row.read(bin).ok_or_else(truncated)?);
        }
        vec![Ok(all)]
    };
    chunks.into_iter().collect()
}
