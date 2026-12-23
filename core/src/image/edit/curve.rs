//! Tone curves: 2 to 8 points joined by a monotone cubic that never overshoots.

/// Most points a curve holds.
pub const MAX_POINTS: usize = 8;
/// Fewest points a curve holds (its two ends).
pub const MIN_POINTS: usize = 2;
/// Closest two points may be along the input axis.
const MIN_GAP: f32 = 0.002;

/// The points `(input, output)` of one curve, both in 0..=1, increasing in input.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    pub points: Vec<(f32, f32)>,
}

impl Default for Curve {
    fn default() -> Self {
        Self {
            points: vec![(0.0, 0.0), (1.0, 1.0)],
        }
    }
}

impl Curve {
    /// A curve through `points`, made safe by [`Curve::clamped`].
    pub fn new(points: &[(f32, f32)]) -> Self {
        Self {
            points: points.to_vec(),
        }
        .clamped()
    }

    /// Points that are not numbers dropped, the rest inside 0..=1, sorted, no two closer than a
    /// small gap, at most [`MAX_POINTS`]. Fewer than [`MIN_POINTS`] left: the straight line.
    pub fn clamped(&self) -> Self {
        let mut points: Vec<(f32, f32)> = self
            .points
            .iter()
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .map(|&(x, y)| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
            .collect();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut kept: Vec<(f32, f32)> = Vec::with_capacity(MAX_POINTS);
        for point in points {
            if kept.last().is_none_or(|last| point.0 - last.0 >= MIN_GAP) {
                kept.push(point);
            }
        }
        kept.truncate(MAX_POINTS);
        if kept.len() < MIN_POINTS {
            return Self::default();
        }
        Self { points: kept }
    }

    /// Every point on the diagonal: the curve changes nothing.
    pub fn is_identity(&self) -> bool {
        self.points.iter().all(|(x, y)| (x - y).abs() < 1e-6)
    }
}

/// A curve ready to be evaluated: the slopes at its points are worked out once.
pub(super) struct Spline {
    x: [f32; MAX_POINTS],
    y: [f32; MAX_POINTS],
    slope: [f32; MAX_POINTS],
    count: usize,
}

impl Spline {
    pub(super) fn new(curve: &Curve) -> Self {
        let curve = curve.clamped();
        let count = curve.points.len();
        let mut spline = Self {
            x: [0.0; MAX_POINTS],
            y: [0.0; MAX_POINTS],
            slope: [0.0; MAX_POINTS],
            count,
        };
        for (i, &(x, y)) in curve.points.iter().enumerate() {
            spline.x[i] = x;
            spline.y[i] = y;
        }
        let secant = |i: usize| (spline.y[i + 1] - spline.y[i]) / (spline.x[i + 1] - spline.x[i]);
        let mut slope = [0.0; MAX_POINTS];
        slope[0] = secant(0);
        slope[count - 1] = secant(count - 2);
        for (k, s) in slope.iter_mut().enumerate().take(count - 1).skip(1) {
            // The harmonic mean of the two secants: zero at a turning point, never above twice
            // the smaller secant, which keeps every piece between its two end values.
            let (a, b) = (secant(k - 1), secant(k));
            *s = if a * b <= 0.0 {
                0.0
            } else {
                2.0 * a * b / (a + b)
            };
        }
        spline.slope = slope;
        spline
    }

    /// The curve at `t`; before the first point and after the last it stays at their values.
    pub(super) fn eval(&self, t: f32) -> f32 {
        let last = self.count - 1;
        if t <= self.x[0] {
            return self.y[0];
        }
        if t >= self.x[last] {
            return self.y[last];
        }
        let i = (0..last).rev().find(|&k| t >= self.x[k]).unwrap_or(0);
        let h = self.x[i + 1] - self.x[i];
        let s = (t - self.x[i]) / h;
        let (s2, s3) = (s * s, s * s * s);
        let value = (2.0 * s3 - 3.0 * s2 + 1.0) * self.y[i]
            + (s3 - 2.0 * s2 + s) * h * self.slope[i]
            + (-2.0 * s3 + 3.0 * s2) * self.y[i + 1]
            + (s3 - s2) * h * self.slope[i + 1];
        value.clamp(0.0, 1.0)
    }
}
