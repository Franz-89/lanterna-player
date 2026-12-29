//! Continuous horizon levelling: which way is up at every moment of a moving 360 recording.
//!
//! The camera's motion samples (accelerometer and gyroscope, already turned into the frame of the
//! 360 view by the caller) are fused once over the whole file into an [`UpTrack`]: the camera's up
//! direction on a fixed grid of [`GRID_STEP`] seconds, which the player turns into the level
//! rotation of the frame being shown ([`crate::video360::projection::level_rotation`]).
//!
//! The fusion is a complementary filter run forward and backward in time:
//! - the gyroscope turns the up estimate from one sample to the next;
//! - the accelerometer (averaged over [`ACC_SMOOTHING`] seconds to remove vibration) pulls it
//!   gently toward its own reading with time constant [`TAU`], weighted by how close its
//!   magnitude is to 1 g (turns and braking add their own acceleration and lean on the gyroscope);
//! - the forward and the backward estimate are averaged: the lag of one pass is the lead of the
//!   other, and a gyroscope bias drifts with opposite signs in the two.
//!
//! Only the tilt is estimated: the up direction says nothing about the heading, which keeps
//! following the camera. A pause of more than [`MAX_GAP`] seconds in the samples starts the filter
//! again from the accelerometer. No I/O and no threads here: the reading is in
//! [`crate::video360::insta360::read_motion`] and the wiring in the player.

/// One motion sample in the frame of the 360 view (x right, y up, z out of lens 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImuSample {
    /// Seconds from the first video frame (negative before it).
    pub t: f64,
    /// Accelerometer, g. At rest it reads +1 g pointing up.
    pub acc: [f64; 3],
    /// Gyroscope, rad/s, the turn of the camera in its own frame (right-hand rule on the view axes'
    /// components; see [`crate::video360::projection`] for the handedness of the view frame).
    pub gyro: [f64; 3],
}

/// Spacing of the track, seconds (100 Hz).
pub const GRID_STEP: f64 = 0.01;
/// Time constant of the pull toward the accelerometer, seconds. Checked on the X3 ride clip: the
/// track moves by at most about 2.5 degrees for any value from 1 to 4 s (5 degrees at 0.5 s, 4 at
/// 8 s) and the picture is level at every moment looked at; 2 s keeps a lean through a bend on
/// the gyroscope while a gyroscope bias of 1 degree per second leaves at most `bias * TAU / 2`, a
/// degree, and only near the ends (see the bias test).
pub const TAU: f64 = 2.0;
/// A pause between two samples longer than this restarts the filter from the accelerometer.
pub const MAX_GAP: f64 = 0.1;
/// The accelerometer is averaged over this many seconds (centred) before it is used.
pub const ACC_SMOOTHING: f64 = 0.1;
/// The accelerometer's weight falls from 1 at exactly 1 g to 0 this far (in g) from it.
pub const ONE_G_BAND: f64 = 0.1;
/// Shortest span of samples that makes a track.
const MIN_SPAN: f64 = 2.0 * GRID_STEP;

/// Most grid entries one track may have (2 million: 5.5 hours at [`GRID_STEP`]). The grid spans
/// the first to the last sample, and those timestamps come from the file: a damaged or crafted
/// one must not be able to ask for gigabytes.
const MAX_GRID_LEN: f64 = 2_000_000.0;

/// The camera's up direction (a unit vector in the frame of the 360 view) over time.
#[derive(Debug, Clone, PartialEq)]
pub struct UpTrack {
    /// Time of `ups[0]`, seconds from the first video frame.
    start: f64,
    /// Seconds between two entries.
    step: f64,
    ups: Vec<[f64; 3]>,
}

impl UpTrack {
    /// A track out of up vectors `step` seconds apart from `start`, normalised. `None` when it is
    /// empty, a vector is zero or not finite, or `start`/`step` are not usable. Any source of the
    /// camera's attitude can make one (the gyroscope fusion here, or a camera's own attitude record).
    pub fn new(start: f64, step: f64, ups: Vec<[f64; 3]>) -> Option<UpTrack> {
        if ups.is_empty() || !start.is_finite() || !(step.is_finite() && step > 0.0) {
            return None;
        }
        let ups = ups.into_iter().map(unit).collect::<Option<Vec<_>>>()?;
        Some(UpTrack { start, step, ups })
    }

    /// Time of the first entry, seconds from the first video frame.
    pub fn start(&self) -> f64 {
        self.start
    }

    /// Time of the last entry.
    pub fn end(&self) -> f64 {
        self.start + (self.ups.len() - 1) as f64 * self.step
    }

    /// The up direction at `t` seconds from the first video frame: linear between the two nearest
    /// entries, normalised; the nearest end outside the track (and for a `t` that is not a number).
    pub fn at(&self, t: f64) -> [f64; 3] {
        let last = self.ups.len() - 1;
        let x = (t - self.start) / self.step;
        if x.is_nan() || x <= 0.0 {
            return self.ups[0];
        }
        if x >= last as f64 {
            return self.ups[last];
        }
        let i = x.floor() as usize;
        let f = x - i as f64;
        let (a, b) = (self.ups[i], self.ups[i + 1]);
        unit([0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * f)).unwrap_or(a)
    }
}

/// Fuses the motion samples of a whole file (in time order, view frame) into an up track; `None`
/// when they span less than two grid steps or never give a direction (an accelerometer reading
/// zero throughout).
pub fn fuse(samples: &[ImuSample]) -> Option<UpTrack> {
    fuse_with(samples, TAU)
}

/// [`fuse`] with another time constant (for tuning).
pub(crate) fn fuse_with(samples: &[ImuSample], tau: f64) -> Option<UpTrack> {
    let (first, last) = (samples.first()?.t, samples.last()?.t);
    if !(first.is_finite() && last.is_finite() && last - first >= MIN_SPAN)
        || samples.iter().any(|s| !s.t.is_finite())
    {
        return None;
    }
    if (last - first) / GRID_STEP >= MAX_GRID_LEN {
        return None;
    }
    let n = ((last - first) / GRID_STEP).floor() as usize + 1;
    let grid = |k: usize| first + k as f64 * GRID_STEP;
    let dirs = smoothed_directions(samples);
    let mut fwd: Vec<Option<[f64; 3]>> = vec![None; n];
    let mut bwd: Vec<Option<[f64; 3]>> = vec![None; n];
    for (s, e) in segments(samples) {
        // Forward: grid point g takes the state after the last sample at or before g.
        let mut f = Filter::seeded(&dirs[s..=e], tau);
        let mut k = grid_index_at_or_after(first, samples[s].t, n);
        for i in s..=e {
            if i > s {
                f.step(&samples[i - 1], &samples[i], dirs[i], 1.0);
            }
            let until = if i < e {
                samples[i + 1].t
            } else {
                f64::INFINITY
            };
            while k < n && grid(k) < until && (i < e || grid(k) <= samples[e].t + 1e-12) {
                fwd[k] = f.up;
                k += 1;
            }
        }
        // Backward: grid point g takes the state after the first sample at or after g.
        let mut b = Filter::seeded_from_end(&dirs[s..=e], tau);
        let mut k = grid_index_at_or_before(first, samples[e].t, n);
        for i in (s..=e).rev() {
            if i < e {
                b.step(&samples[i + 1], &samples[i], dirs[i], -1.0);
            }
            let after = if i > s {
                samples[i - 1].t
            } else {
                f64::NEG_INFINITY
            };
            while let Some(kk) = k {
                let g = grid(kk);
                if !(g > after && (i > s || g >= samples[s].t - 1e-12)) {
                    break;
                }
                bwd[kk] = b.up;
                k = kk.checked_sub(1);
            }
        }
    }
    let mut ups = Vec::with_capacity(n);
    let mut held: Option<[f64; 3]> = None;
    for (f, b) in fwd.into_iter().zip(bwd) {
        let v = match (f, b) {
            (Some(f), Some(b)) => unit([f[0] + b[0], f[1] + b[1], f[2] + b[2]]).or(Some(f)),
            (one, other) => one.or(other),
        };
        // Grid points inside a pause hold the value before it.
        held = v.or(held);
        ups.push(held);
    }
    let first_value = ups.iter().flatten().next().copied()?;
    UpTrack::new(
        first,
        GRID_STEP,
        ups.into_iter().map(|u| u.unwrap_or(first_value)).collect(),
    )
}

/// The complementary filter of one pass.
struct Filter {
    /// Current up estimate, `None` until a direction is known.
    up: Option<[f64; 3]>,
    tau: f64,
}

impl Filter {
    fn seeded(dirs: &[Option<([f64; 3], f64)>], tau: f64) -> Filter {
        Filter {
            up: dirs.iter().flatten().next().map(|d| d.0),
            tau,
        }
    }

    fn seeded_from_end(dirs: &[Option<([f64; 3], f64)>], tau: f64) -> Filter {
        Filter {
            up: dirs.iter().rev().flatten().next().map(|d| d.0),
            tau,
        }
    }

    /// Moves from sample `from` to sample `to`: the gyroscope turns the estimate (`sense` -1 when
    /// going back in time), then the accelerometer's direction at `to` (with its weight) pulls it.
    fn step(&mut self, from: &ImuSample, to: &ImuSample, dir: Option<([f64; 3], f64)>, sense: f64) {
        let dt = (to.t - from.t) * sense;
        let Some(mut u) = self.up else {
            self.up = dir.map(|d| d.0);
            return;
        };
        if dt > 0.0 {
            // Mean rate over the step; the up vector seen from the camera turns against it.
            let w = [0, 1, 2].map(|k| -0.5 * (from.gyro[k] + to.gyro[k]) * dt * sense);
            u = rotate(u, w);
            if let Some((d, weight)) = dir {
                let k = (weight * dt / self.tau).min(1.0);
                u = [0, 1, 2].map(|i| u[i] + k * (d[i] - u[i]));
            }
        }
        self.up = unit(u).or(self.up);
    }

    /// The filter's disagreement with the accelerometer, for the gyroscope fit: the weighted mean
    /// square angle (degrees squared) and the total weight.
    #[cfg(test)]
    fn disagreement(&self, dir: Option<([f64; 3], f64)>) -> (f64, f64) {
        match (self.up, dir) {
            (Some(u), Some((d, w))) => {
                let c = (u[0] * d[0] + u[1] * d[1] + u[2] * d[2]).clamp(-1.0, 1.0);
                (w * c.acos().to_degrees().powi(2), w)
            }
            _ => (0.0, 0.0),
        }
    }
}

/// `v` turned by the rotation vector `w` (axis times angle, radians; Rodrigues).
fn rotate(v: [f64; 3], w: [f64; 3]) -> [f64; 3] {
    let a = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
    if a < 1e-15 {
        return v;
    }
    let k = w.map(|x| x / a);
    let (c, s) = (a.cos(), a.sin());
    let kxv = cross(k, v);
    let kv = k[0] * v[0] + k[1] * v[1] + k[2] * v[2];
    [0, 1, 2].map(|i| v[i] * c + kxv[i] * s + k[i] * kv * (1.0 - c))
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (n.is_finite() && n > 1e-12).then(|| v.map(|x| x / n))
}

/// The accelerometer's direction at every sample, averaged over [`ACC_SMOOTHING`] seconds centred
/// on it (within the sample's own stretch between pauses), with its weight
/// `clamp(1 - | |a| - 1 g | / ONE_G_BAND, 0, 1)`. `None` where the average is zero.
fn smoothed_directions(samples: &[ImuSample]) -> Vec<Option<([f64; 3], f64)>> {
    let mut out = vec![None; samples.len()];
    let half = ACC_SMOOTHING / 2.0;
    for (s, e) in segments(samples) {
        // Prefix sums over the stretch, two cursors for the window.
        let mut sums = vec![[0.0f64; 3]; e - s + 2];
        for i in s..=e {
            let p = sums[i - s];
            sums[i - s + 1] = [0, 1, 2].map(|k| {
                p[k] + if samples[i].acc[k].is_finite() {
                    samples[i].acc[k]
                } else {
                    0.0
                }
            });
        }
        let (mut lo, mut hi) = (s, s);
        for i in s..=e {
            let t = samples[i].t;
            while samples[lo].t < t - half {
                lo += 1;
            }
            while hi < e && samples[hi + 1].t <= t + half {
                hi += 1;
            }
            let count = (hi - lo + 1) as f64;
            let m = [0, 1, 2].map(|k| (sums[hi - s + 1][k] - sums[lo - s][k]) / count);
            let mag = (m[0] * m[0] + m[1] * m[1] + m[2] * m[2]).sqrt();
            out[i] = unit(m).map(|d| (d, (1.0 - (mag - 1.0).abs() / ONE_G_BAND).clamp(0.0, 1.0)));
        }
    }
    out
}

/// The stretches `(first, last)` of samples without a pause longer than [`MAX_GAP`] (or a step
/// back in time) inside.
fn segments(samples: &[ImuSample]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut s = 0;
    for i in 1..samples.len() {
        let dt = samples[i].t - samples[i - 1].t;
        if !(0.0..=MAX_GAP).contains(&dt) {
            out.push((s, i - 1));
            s = i;
        }
    }
    if !samples.is_empty() {
        out.push((s, samples.len() - 1));
    }
    out
}

/// The first grid index whose time is at or after `t`.
fn grid_index_at_or_after(first: f64, t: f64, n: usize) -> usize {
    (((t - first) / GRID_STEP - 1e-9).ceil().max(0.0) as usize).min(n)
}

/// The last grid index whose time is at or before `t`.
fn grid_index_at_or_before(first: f64, t: f64, n: usize) -> Option<usize> {
    let k = ((t - first) / GRID_STEP + 1e-9).floor();
    (k >= 0.0).then(|| (k as usize).min(n - 1))
}

/// How far the gyroscope-carried estimate strays from the accelerometer over a whole recording:
/// the RMS angle (degrees), weighted as the filter weighs the accelerometer, of one forward pass.
/// A gyroscope read with the wrong axes or scale strays further: this is the fit that proves a
/// camera's gyroscope mapping on real footage (see the alignment camera table).
#[cfg(test)]
pub(crate) fn gyro_fit_residual(samples: &[ImuSample]) -> f64 {
    let dirs = smoothed_directions(samples);
    let (mut sum, mut weight) = (0.0, 0.0);
    for (s, e) in segments(samples) {
        let mut f = Filter::seeded(&dirs[s..=e], TAU);
        for i in s + 1..=e {
            f.step(&samples[i - 1], &samples[i], dirs[i], 1.0);
            let (d, w) = f.disagreement(dirs[i]);
            sum += d;
            weight += w;
        }
    }
    if weight > 0.0 {
        (sum / weight).sqrt()
    } else {
        f64::INFINITY
    }
}

#[cfg(test)]
mod tests;
