//! Tone curves: 2 to 8 points joined by a monotone cubic that never overshoots.

/// Most points a curve holds.
pub const MAX_POINTS: usize = 8;
/// Fewest points a curve holds (its two ends).
pub const MIN_POINTS: usize = 2;
/// Closest two points may be along the input axis.
const MIN_GAP: f32 = 0.002;
/// Closest a point is put or moved to another one: clear of the gap where [`Curve::clamped`] drops it.
const EDIT_GAP: f32 = 2.0 * MIN_GAP;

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

    /// The point at `index` is one of the two ends, which move but are never removed.
    pub fn is_end(&self, index: usize) -> bool {
        index == 0 || index + 1 >= self.points.len()
    }

    /// The curve with one more point between its ends, and the index of that point. `None` when it is full,
    /// when a point is there already along the input axis, and beyond the ends.
    pub fn with_point(&self, x: f32, y: f32) -> Option<(Self, usize)> {
        if self.points.len() >= MAX_POINTS || !x.is_finite() || !y.is_finite() {
            return None;
        }
        let at = self.points.partition_point(|p| p.0 < x);
        let before = self.points.get(at.checked_sub(1)?)?;
        let after = self.points.get(at)?;
        if x - before.0 < EDIT_GAP || after.0 - x < EDIT_GAP {
            return None;
        }
        let mut points = self.points.clone();
        points.insert(at, (x, y.clamp(0.0, 1.0)));
        Some((Self { points }, at))
    }

    /// The curve with the point at `index` moved, never past its neighbours.
    pub fn with_point_at(&self, index: usize, x: f32, y: f32) -> Self {
        let mut points = self.points.clone();
        if index < points.len() && x.is_finite() && y.is_finite() {
            let low = index
                .checked_sub(1)
                .map_or(0.0, |before| points[before].0 + EDIT_GAP);
            let high = points
                .get(index + 1)
                .map_or(1.0, |after| after.0 - EDIT_GAP);
            // Two neighbours with no room between them: the point stays where it is.
            let x = if low <= high {
                x.clamp(low, high)
            } else {
                points[index].0
            };
            points[index] = (x, y.clamp(0.0, 1.0));
        }
        Self { points }
    }

    /// The curve without the point at `index`; `None` for an end and for a point it does not have.
    pub fn without_point(&self, index: usize) -> Option<Self> {
        if self.is_end(index) {
            return None;
        }
        let mut points = self.points.clone();
        points.remove(index);
        Some(Self { points })
    }

    /// The curve at `steps` + 1 even places from 0 to 1, to draw it.
    pub fn sampled(&self, steps: usize) -> Vec<(f32, f32)> {
        let spline = Spline::new(self);
        let steps = steps.max(1);
        (0..=steps)
            .map(|i| i as f32 / steps as f32)
            .map(|x| (x, spline.eval(x)))
            .collect()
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
