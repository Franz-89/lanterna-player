//! Where the pixels of the edited picture come from: turn, mirror, straighten and crop as one
//! affine map from an output pixel to a position in the source.

use super::adjustments::Adjustments;

/// `x' = a x + b y + c`, `y' = d x + e y + f`.
pub(crate) type Affine = [f64; 6];

pub(crate) const IDENTITY: Affine = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];

/// `outer` after `inner`.
pub(crate) fn compose(outer: &Affine, inner: &Affine) -> Affine {
    let [a, b, c, d, e, f] = *outer;
    let [p, q, r, s, t, u] = *inner;
    [
        a * p + b * s,
        a * q + b * t,
        a * r + b * u + c,
        d * p + e * s,
        d * q + e * t,
        d * r + e * u + f,
    ]
}

/// The map from the edited picture to the source of one set of adjustments.
#[derive(Clone, Debug)]
pub struct Geometry {
    source: (u32, u32),
    size: (u32, u32),
    map: Affine,
    straightened: bool,
}

/// The size of the picture after turn and crop.
pub fn output_size(adjustments: &Adjustments, width: u32, height: u32) -> (u32, u32) {
    Geometry::new(adjustments, width, height).size
}

impl Geometry {
    /// For a source of `width` x `height`; the adjustments are clamped first.
    pub fn new(adjustments: &Adjustments, width: u32, height: u32) -> Self {
        let a = adjustments.clamped();
        let (sw, sh) = (f64::from(width), f64::from(height));
        let (tw, th) = if a.turns % 2 == 1 { (sh, sw) } else { (sw, sh) };
        // The crop in whole pixels of the turned picture: no pixel is ever split.
        let edge = |start: f32, size: f32, whole: f64| {
            let first = (f64::from(start) * whole).round().min(whole - 1.0);
            let last = (f64::from(start + size) * whole)
                .round()
                .clamp(first + 1.0, whole);
            (first, last - first)
        };
        let (x0, w) = edge(a.crop.x, a.crop.width, tw);
        let (y0, h) = edge(a.crop.y, a.crop.height, th);

        // From the output, step by step, to the source.
        let mut map = [1.0, 0.0, x0, 0.0, 1.0, y0];
        let straightened = a.straighten.abs() > 1e-6;
        if straightened {
            let (sin, cos) = f64::from(a.straighten).to_radians().sin_cos();
            let (cx, cy) = (tw / 2.0, th / 2.0);
            // Undo a clockwise turn of the picture about its centre.
            let turn = [
                cos,
                sin,
                cx - cos * cx - sin * cy,
                -sin,
                cos,
                cy + sin * cx - cos * cy,
            ];
            map = compose(&turn, &map);
        }
        if a.mirror {
            map = compose(&[-1.0, 0.0, tw, 0.0, 1.0, 0.0], &map);
        }
        let unturn = match a.turns {
            1 => [0.0, 1.0, 0.0, -1.0, 0.0, sh],
            2 => [-1.0, 0.0, sw, 0.0, -1.0, sh],
            3 => [0.0, -1.0, sw, 1.0, 0.0, 0.0],
            _ => IDENTITY,
        };
        map = compose(&unturn, &map);
        Self {
            source: (width, height),
            size: (w as u32, h as u32),
            map,
            straightened,
        }
    }

    /// Width and height of the edited picture.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Width and height of the source.
    pub fn source(&self) -> (u32, u32) {
        self.source
    }

    /// Only turn, mirror and crop: every output pixel is one source pixel, unchanged.
    pub fn is_lossless(&self) -> bool {
        !self.straightened
    }

    /// The position in the source, in pixels (the centre of pixel `i` is `i + 0.5`), of the centre
    /// of output pixel `(x, y)`.
    pub fn source_position(&self, x: u32, y: u32) -> (f64, f64) {
        let [a, b, c, d, e, f] = self.map;
        let (px, py) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
        (a * px + b * py + c, d * px + e * py + f)
    }

    /// The map with both pictures measured from 0 to 1 across and down, for the previews.
    pub(crate) fn normalised(&self) -> Affine {
        let [a, b, c, d, e, f] = self.map;
        let (w, h) = (f64::from(self.size.0), f64::from(self.size.1));
        let (sw, sh) = (f64::from(self.source.0), f64::from(self.source.1));
        [
            a * w / sw,
            b * h / sw,
            c / sw,
            d * w / sh,
            e * h / sh,
            f / sh,
        ]
    }

    /// The position is on the source picture (a straightened picture has empty corners).
    pub fn contains(&self, position: (f64, f64)) -> bool {
        const SLACK: f64 = 1e-6;
        let (w, h) = (f64::from(self.source.0), f64::from(self.source.1));
        position.0 >= -SLACK
            && position.1 >= -SLACK
            && position.0 <= w + SLACK
            && position.1 <= h + SLACK
    }
}
