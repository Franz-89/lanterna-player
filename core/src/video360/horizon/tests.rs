use super::*;

fn angle(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (a, b) = (unit(a).unwrap(), unit(b).unwrap());
    (a[0] * b[0] + a[1] * b[1] + a[2] * b[2])
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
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
            ImuSample {
                t,
                acc: [0, 1, 2].map(|k| u[k] + x[k]),
                gyro: gyro(t),
            }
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
    let s = synth(
        0.0,
        10.0,
        1000.0,
        |t| rolled(rate, t),
        |_| [0.0; 3],
        |_| [0.0, 0.0, rate],
    );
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
    let s = synth(
        -0.5,
        10.0,
        1000.0,
        |_| up,
        |_| [0.0; 3],
        |_| [0.0, 0.0, bias],
    );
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
        assert!(
            (err - end_bound(t)).abs() < 0.05,
            "t={t}: {err} against {}",
            end_bound(t)
        );
        t += 0.05;
    }
    assert!(
        angle(track.at(4.5), up) < 0.01,
        "the passes cancel in the middle"
    );
}

#[test]
fn a_turn_pushing_sideways_does_not_pull_the_horizon() {
    // Upright and still; from 3 to 6 s the accelerometer reads 1.3 g leaning to the right.
    let side = |t: f64| {
        if (3.0..6.0).contains(&t) {
            [0.83, 0.0, 0.0]
        } else {
            [0.0; 3]
        }
    };
    let s = synth(0.0, 9.0, 1000.0, |_| [0.0, 1.0, 0.0], side, |_| [0.0; 3]);
    assert!(
        s.iter()
            .any(|x| ((x.acc[0].powi(2) + x.acc[1].powi(2)).sqrt() - 1.3).abs() < 0.01)
    );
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
    let mut s = synth(
        0.0,
        5.0,
        1000.0,
        |_| [0.0, 1.0, 0.0],
        |_| [0.0; 3],
        |_| [0.0; 3],
    );
    s.extend(synth(
        6.0,
        5.0,
        1000.0,
        |_| tipped,
        |_| [0.0; 3],
        |_| [0.0; 3],
    ));
    let track = fuse(&s).expect("track");
    for t in [0.0, 2.0, 4.99, 5.0] {
        assert!(angle(track.at(t), [0.0, 1.0, 0.0]) < 1.0, "t={t}");
    }
    for t in [6.0, 6.01, 6.2, 8.0, 11.0] {
        assert!(
            angle(track.at(t), tipped) < 1.0,
            "t={t}: {}",
            angle(track.at(t), tipped)
        );
    }
    // A step back in time is a pause too.
    let mut back = synth(
        0.0,
        1.0,
        1000.0,
        |_| [0.0, 1.0, 0.0],
        |_| [0.0; 3],
        |_| [0.0; 3],
    );
    back.extend(synth(
        0.5,
        1.0,
        1000.0,
        |_| tipped,
        |_| [0.0; 3],
        |_| [0.0; 3],
    ));
    assert_eq!(segments(&back).len(), 2);
    assert!(fuse(&back).is_some());
}

#[test]
fn the_track_interpolates_and_clamps_and_short_input_gives_none() {
    let t = UpTrack::new(
        1.0,
        0.5,
        vec![[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 2.0]],
    )
    .expect("track");
    assert_eq!((t.start(), t.end()), (1.0, 2.0));
    assert_eq!(t.at(1.0), [0.0, 1.0, 0.0]);
    assert_eq!(t.at(1.5), [1.0, 0.0, 0.0]);
    let mid = t.at(1.25);
    let h = std::f64::consts::FRAC_1_SQRT_2;
    assert!(
        (mid[0] - h).abs() < 1e-12 && (mid[1] - h).abs() < 1e-12 && mid[2] == 0.0,
        "{mid:?}"
    );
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
    let still =
        |secs: f64, acc: [f64; 3]| synth(0.0, secs, 1000.0, |_| acc, |_| [0.0; 3], |_| [0.0; 3]);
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
fn a_far_off_last_timestamp_gives_no_track_instead_of_a_huge_allocation() {
    // 100 samples over 0.1 s, then one a billion seconds later: an unbounded grid would ask for
    // gigabytes. The input is refused quickly (and a plausible long recording still works).
    let mut samples = synth(
        0.0,
        0.1,
        1000.0,
        |_| [0.0, 1.0, 0.0],
        |_| [0.0; 3],
        |_| [0.0; 3],
    );
    let mut last = samples[samples.len() - 1];
    last.t = 1.0e9;
    samples.push(last);
    assert!(fuse(&samples).is_none());
    last.t = 1.0e300;
    samples[100] = last;
    assert!(fuse(&samples).is_none());
    // Just inside the cap (an hour, sparse samples) still fuses.
    let mut long = synth(
        0.0,
        1.0,
        10.0,
        |_| [0.0, 1.0, 0.0],
        |_| [0.0; 3],
        |_| [0.0; 3],
    );
    long.last_mut().unwrap().t = 3600.0;
    assert!(fuse(&long).is_some());
}

#[test]
fn the_fit_residual_prefers_the_gyroscope_that_matches_the_accelerometer() {
    let rate = 30f64.to_radians();
    let good = synth(
        0.0,
        8.0,
        500.0,
        |t| rolled(rate, t),
        |_| [0.0; 3],
        |_| [0.0, 0.0, rate],
    );
    let flipped: Vec<ImuSample> = good
        .iter()
        .map(|s| ImuSample {
            gyro: s.gyro.map(|x| -x),
            ..*s
        })
        .collect();
    assert!(gyro_fit_residual(&good) < 1.0);
    assert!(gyro_fit_residual(&flipped) > 10.0 * gyro_fit_residual(&good).max(0.1));
}
