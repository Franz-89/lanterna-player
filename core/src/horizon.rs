//! Continuous horizon levelling: which way is up at every moment of a moving 360 recording.
//!
//! The camera's motion samples (accelerometer and gyroscope, already turned into the frame of the
//! 360 view by the caller) are fused once over the whole file into an [`UpTrack`]: the camera's up
//! direction on a fixed grid of [`GRID_STEP`] seconds, which the player turns into the level
//! rotation of the frame being shown ([`crate::projection::level_rotation`]).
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
//! [`crate::insta360::read_motion`] and the wiring in the player.

/// One motion sample in the frame of the 360 view (x right, y up, z out of lens 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImuSample {
    /// Seconds from the first video frame (negative before it).
    pub t: f64,
    /// Accelerometer, g. At rest it reads +1 g pointing up.
    pub acc: [f64; 3],
    /// Gyroscope, rad/s, the turn of the camera in its own frame (right-hand rule on the view axes'
    /// components; see [`crate::projection`] for the handedness of the view frame).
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
    if !(first.is_finite() && last.is_finite() && last - first >= MIN_SPAN) || samples.iter().any(|s| !s.t.is_finite()) {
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
            let until = if i < e { samples[i + 1].t } else { f64::INFINITY };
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
            let after = if i > s { samples[i - 1].t } else { f64::NEG_INFINITY };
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
    UpTrack::new(first, GRID_STEP, ups.into_iter().map(|u| u.unwrap_or(first_value)).collect())
}

/// The complementary filter of one pass.
struct Filter {
    /// Current up estimate, `None` until a direction is known.
    up: Option<[f64; 3]>,
    tau: f64,
}

impl Filter {
    fn seeded(dirs: &[Option<([f64; 3], f64)>], tau: f64) -> Filter {
        Filter { up: dirs.iter().flatten().next().map(|d| d.0), tau }
    }

    fn seeded_from_end(dirs: &[Option<([f64; 3], f64)>], tau: f64) -> Filter {
        Filter { up: dirs.iter().rev().flatten().next().map(|d| d.0), tau }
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
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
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
            sums[i - s + 1] = [0, 1, 2].map(|k| p[k] + if samples[i].acc[k].is_finite() { samples[i].acc[k] } else { 0.0 });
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
/// camera's gyroscope mapping on real footage (see `projection::IMU_AXES`).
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
    if weight > 0.0 { (sum / weight).sqrt() } else { f64::INFINITY }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn angle(a: [f64; 3], b: [f64; 3]) -> f64 {
        let (a, b) = (unit(a).unwrap(), unit(b).unwrap());
        (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0).acos().to_degrees()
    }

    /// Samples at `rate` Hz over `secs` seconds from `t0`: `up(t)` the true up (view frame) read by
    /// the accelerometer at 1 g plus `extra(t)`, `gyro(t)` the gyroscope.
    fn synth(
        t0: f64,
        secs: f64,
        rate: f64,
        up: impl Fn(f64) -> [f64; 3],
        extra: impl Fn(f64) -> [f64; 3],
        gyro: impl Fn(f64) -> [f64; 3],
    ) -> Vec<ImuSample> {
        let n = (secs * rate).round() as usize;
        (0..=n)
            .map(|i| {
                let t = t0 + i as f64 / rate;
                let (u, x) = (up(t), extra(t));
                ImuSample { t, acc: [0, 1, 2].map(|k| u[k] + x[k]), gyro: gyro(t) }
            })
            .collect()
    }

    /// Up seen from a camera rolling at `rate` rad/s about its forward axis (z), from upright.
    fn rolled(rate: f64, t: f64) -> [f64; 3] {
        // The camera turns by +a about z; the world's up seen from it turns by -a.
        let a = -rate * t;
        [-a.sin(), a.cos(), 0.0]
    }

    #[test]
    fn a_camera_rolling_steadily_is_followed_within_a_degree_to_the_ends() {
        let rate = 20f64.to_radians();
        let s = synth(0.0, 10.0, 1000.0, |t| rolled(rate, t), |_| [0.0; 3], |_| [0.0, 0.0, rate]);
        let track = fuse(&s).expect("track");
        for t in [0.0, 0.005, 0.1, 2.5, 5.0, 7.77, 9.9, 9.995, 10.0] {
            let err = angle(track.at(t), rolled(rate, t));
            assert!(err < 1.0, "t={t}: {err} degrees");
        }
        // The camera turned 200 degrees: the track really follows it, it is not stuck.
        assert!(angle(track.at(0.0), track.at(10.0)) > 150.0);
    }

    /// A constant gyroscope bias `b` drags each pass by `b * tau` once it has settled, with opposite
    /// signs forward and backward, so the two cancel in the middle. Within a few `tau` of an end
    /// only the pass that started there is still fresh: forward error `b tau (1 - e^(-t/tau))`,
    /// backward `-b tau (1 - e^(-(T-t)/tau))`, average `b tau / 2 (e^(-(T-t)/tau) - e^(-t/tau))`,
    /// which reaches `b tau / 2` at the ends: 1 degree for 1 degree per second at tau = 2 s. That is
    /// the bound checked here, with the middle checked to cancel. Weighting the passes by how
    /// settled the other is would remove this end error (0.001 degrees), but trusts the single
    /// accelerometer reading each pass starts from: a 0.2 g push during the first 0.3 s then shows
    /// 11 degrees at the start instead of 6. Recordings start and end in the hand, and the still X3
    /// sample's gyroscope is off by only 0.18 degrees per second (0.18 degrees at the ends), so the
    /// plain average stays.
    #[test]
    fn a_still_tilted_camera_with_a_gyroscope_bias_stays_within_a_degree() {
        let up = [15f64.to_radians().sin(), 15f64.to_radians().cos(), 0.0];
        let bias = 1f64.to_radians();
        // The bias turns about the forward axis, the one that moves up the most.
        let s = synth(-0.5, 10.0, 1000.0, |_| up, |_| [0.0; 3], |_| [0.0, 0.0, bias]);
        let track = fuse(&s).expect("track");
        let end_bound = |t: f64| {
            let (a, c) = ((-(t + 0.5) / TAU).exp(), (-(9.5 - t) / TAU).exp());
            // 1 degree per second of bias.
            TAU / 2.0 * (c - a).abs()
        };
        let mut t = -0.5;
        while t <= 9.5 {
            let err = angle(track.at(t), up);
            assert!(err < 1.0, "t={t}: {err} degrees");
            // The shape the bias predicts, to a few hundredths of a degree.
            assert!((err - end_bound(t)).abs() < 0.05, "t={t}: {err} against {}", end_bound(t));
            t += 0.05;
        }
        assert!(angle(track.at(4.5), up) < 0.01, "the passes cancel in the middle");
    }

    #[test]
    fn a_turn_pushing_sideways_does_not_pull_the_horizon() {
        // Upright and still; from 3 to 6 s the accelerometer reads 1.3 g leaning to the right.
        let side = |t: f64| if (3.0..6.0).contains(&t) { [0.83, 0.0, 0.0] } else { [0.0; 3] };
        let s = synth(0.0, 9.0, 1000.0, |_| [0.0, 1.0, 0.0], side, |_| [0.0; 3]);
        assert!(s.iter().any(|x| ((x.acc[0].powi(2) + x.acc[1].powi(2)).sqrt() - 1.3).abs() < 0.01));
        let track = fuse(&s).expect("track");
        let mut t = 0.0;
        while t <= 9.0 {
            let err = angle(track.at(t), [0.0, 1.0, 0.0]);
            assert!(err < 1.0, "t={t}: {err} degrees");
            t += 0.01;
        }
    }

    #[test]
    fn a_pause_in_the_samples_starts_the_filter_again_from_the_accelerometer() {
        // Upright until 5 s; no samples for 1 s while the camera is tipped 60 degrees (the
        // gyroscope saw nothing); then still. Without a restart the filter would take seconds to
        // get there; with one the new tilt is there from the first sample after the pause.
        let tipped = [60f64.to_radians().sin(), 60f64.to_radians().cos(), 0.0];
        let mut s = synth(0.0, 5.0, 1000.0, |_| [0.0, 1.0, 0.0], |_| [0.0; 3], |_| [0.0; 3]);
        s.extend(synth(6.0, 5.0, 1000.0, |_| tipped, |_| [0.0; 3], |_| [0.0; 3]));
        let track = fuse(&s).expect("track");
        for t in [0.0, 2.0, 4.99, 5.0] {
            assert!(angle(track.at(t), [0.0, 1.0, 0.0]) < 1.0, "t={t}");
        }
        for t in [6.0, 6.01, 6.2, 8.0, 11.0] {
            assert!(angle(track.at(t), tipped) < 1.0, "t={t}: {}", angle(track.at(t), tipped));
        }
        // A step back in time is a pause too.
        let mut back = synth(0.0, 1.0, 1000.0, |_| [0.0, 1.0, 0.0], |_| [0.0; 3], |_| [0.0; 3]);
        back.extend(synth(0.5, 1.0, 1000.0, |_| tipped, |_| [0.0; 3], |_| [0.0; 3]));
        assert_eq!(segments(&back).len(), 2);
        assert!(fuse(&back).is_some());
    }

    #[test]
    fn the_track_interpolates_and_clamps_and_short_input_gives_none() {
        let t = UpTrack::new(1.0, 0.5, vec![[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 2.0]]).expect("track");
        assert_eq!((t.start(), t.end()), (1.0, 2.0));
        assert_eq!(t.at(1.0), [0.0, 1.0, 0.0]);
        assert_eq!(t.at(1.5), [1.0, 0.0, 0.0]);
        let mid = t.at(1.25);
        let h = std::f64::consts::FRAC_1_SQRT_2;
        assert!((mid[0] - h).abs() < 1e-12 && (mid[1] - h).abs() < 1e-12 && mid[2] == 0.0, "{mid:?}");
        // Normalised entries; the ends clamp; a time that is not a number takes the first entry.
        assert_eq!(t.at(2.0), [0.0, 0.0, 1.0]);
        assert_eq!(t.at(99.0), [0.0, 0.0, 1.0]);
        assert_eq!(t.at(-5.0), [0.0, 1.0, 0.0]);
        assert_eq!(t.at(f64::NAN), [0.0, 1.0, 0.0]);
        // Bad tracks.
        assert!(UpTrack::new(0.0, 0.01, vec![]).is_none());
        assert!(UpTrack::new(0.0, 0.0, vec![[0.0, 1.0, 0.0]]).is_none());
        assert!(UpTrack::new(f64::NAN, 0.01, vec![[0.0, 1.0, 0.0]]).is_none());
        assert!(UpTrack::new(0.0, 0.01, vec![[0.0, 0.0, 0.0]]).is_none());
        // Empty, one sample, too short a span, an accelerometer reading nothing.
        let still = |secs: f64, acc: [f64; 3]| synth(0.0, secs, 1000.0, |_| acc, |_| [0.0; 3], |_| [0.0; 3]);
        assert!(fuse(&[]).is_none());
        assert!(fuse(&still(0.0, [0.0, 1.0, 0.0])).is_none());
        assert!(fuse(&still(0.01, [0.0, 1.0, 0.0])).is_none());
        assert!(fuse(&still(1.0, [0.0, 0.0, 0.0])).is_none());
        let mut nan = still(1.0, [0.0, 1.0, 0.0]);
        nan[3].t = f64::NAN;
        assert!(fuse(&nan).is_none());
        // A one-second still recording: 101 entries from its first sample, all upright.
        let track = fuse(&still(1.0, [0.0, 1.0, 0.0])).expect("track");
        assert_eq!(track.ups.len(), 101);
        assert!(track.ups.iter().all(|u| angle(*u, [0.0, 1.0, 0.0]) < 1e-6));
    }

    #[test]
    fn the_fit_residual_prefers_the_gyroscope_that_matches_the_accelerometer() {
        let rate = 30f64.to_radians();
        let good = synth(0.0, 8.0, 500.0, |t| rolled(rate, t), |_| [0.0; 3], |_| [0.0, 0.0, rate]);
        let flipped: Vec<ImuSample> = good.iter().map(|s| ImuSample { gyro: s.gyro.map(|x| -x), ..*s }).collect();
        assert!(gyro_fit_residual(&good) < 1.0);
        assert!(gyro_fit_residual(&flipped) > 10.0 * gyro_fit_residual(&good).max(0.1));
    }
}
