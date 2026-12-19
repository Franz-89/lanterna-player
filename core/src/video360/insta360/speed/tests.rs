use super::*;

/// Samples every 0.25 s for `secs`, with the playback clock advancing at `rate` and the
/// audio-video offset growing linearly to `avsync_end`.
fn run(secs: f64, rate: f64, avsync_end: f64, speed: f64) -> Vec<Sample> {
    let n = (secs / 0.25) as usize;
    (0..=n)
        .map(|i| {
            let t = i as f64 * 0.25;
            Sample {
                wall: 100.0 + t,
                playback: 10.0 + t * rate * speed,
                avsync: avsync_end * t / secs,
                speed,
                dropped: 0.0,
            }
        })
        .collect()
}

#[test]
fn not_enough_samples_wait() {
    assert_eq!(judge(&[]), Verdict::Wait);
    assert_eq!(judge(&run(3.0, 1.0, 0.0, 1.0)), Verdict::Wait);
    assert_eq!(judge(&run(3.4, 0.45, 2.0, 1.0)), Verdict::Wait);
}

#[test]
fn a_smooth_pair_is_fine() {
    // 19.82 s and 20.04 s of video in 20 s, no drops, audio in step (Task 5 numbers).
    for rate in [0.99, 1.0, 1.002] {
        assert_eq!(judge(&run(4.0, rate, 0.04, 1.0)), Verdict::Fine);
    }
    assert_eq!(judge(&run(4.0, 1.0, 0.0, 2.0)), Verdict::Fine);
    assert_eq!(judge(&run(4.0, 1.0, 0.0, 0.5)), Verdict::Fine);
}

#[test]
fn the_x5_numbers_are_too_slow() {
    // 9.88 s of video in 20 s; or audio a second off after 4 s.
    assert_eq!(judge(&run(4.0, 0.49, 0.0, 1.0)), Verdict::TooSlow);
    assert_eq!(judge(&run(4.0, 1.0, 1.0, 1.0)), Verdict::TooSlow);
    assert_eq!(judge(&run(4.0, 0.45, 1.0, 1.0)), Verdict::TooSlow);
}

#[test]
fn each_signal_alone_is_enough_and_small_wobbles_are_not() {
    assert_eq!(judge(&run(4.0, 0.80, 0.0, 1.0)), Verdict::TooSlow);
    assert_eq!(judge(&run(4.0, 0.90, 0.1, 1.0)), Verdict::Fine);
    assert_eq!(judge(&run(4.0, 1.0, 1.4, 1.0)), Verdict::TooSlow);
    // The X3 on this PC: 0.95x and 0.08 s after 4 s is not flagged.
    assert_eq!(judge(&run(4.0, 0.95, 0.08, 1.0)), Verdict::Fine);
}

#[test]
fn a_start_up_hiccup_in_the_settle_time_is_ignored() {
    let mut s = run(4.0, 1.0, 0.0, 1.0);
    // The first half second: nothing played, many drops, audio far off.
    for x in s.iter_mut().filter(|x| x.wall - 100.0 < 0.5) {
        x.playback = 10.0;
        x.avsync = 3.0;
    }
    assert_eq!(judge(&s), Verdict::Fine);
}

/// Feeds `readings` to a window one by one; returns the wall time of the first TooSlow, and
/// whether a Fine came before it.
fn feed(w: &mut Window, readings: &[Sample]) -> (Option<f64>, bool) {
    let mut fine = false;
    for s in readings {
        match w.push(*s) {
            Verdict::TooSlow => return (Some(s.wall), fine),
            Verdict::Fine => fine = true,
            Verdict::Wait => {}
        }
    }
    (None, fine)
}

/// Readings every `step` seconds of wall clock from `wall`, playback from `playback` at `rate`.
fn steady(wall: f64, playback: f64, secs: f64, step: f64, rate: f64) -> Vec<Sample> {
    let n = (secs / step).round() as usize;
    (0..=n)
        .map(|i| {
            let t = i as f64 * step;
            Sample {
                wall: wall + t,
                playback: playback + t * rate,
                avsync: 0.0,
                speed: 1.0,
                dropped: 0.0,
            }
        })
        .collect()
}

/// The X5 on the development PC, release build (wall, playback-time, avsync): real time for
/// about 5 s after the first frame, then 0.44x with readings only every 0.4-0.5 s.
const X5: [(f64, f64, f64); 24] = [
    (1.895, 0.640, 0.000),
    (2.495, 1.280, 0.000),
    (3.095, 1.840, 0.000),
    (3.645, 2.400, 0.000),
    (4.205, 2.960, 0.000),
    (4.744, 3.480, 0.003),
    (5.407, 4.160, 0.000),
    (5.975, 4.720, 0.000),
    (6.576, 5.320, 0.068),
    (7.366, 5.800, 0.381),
    (8.690, 6.480, 1.053),
    (9.608, 6.880, 1.573),
    (10.524, 7.280, 2.090),
    (11.438, 7.680, 2.608),
    (12.391, 8.120, 3.119),
    (13.302, 8.520, 3.628),
    (14.255, 8.920, 4.177),
    (15.146, 9.320, 4.666),
    (16.034, 9.720, 5.156),
    (16.945, 10.160, 5.628),
    (17.842, 10.560, 6.075),
    (18.559, 10.880, 0.000),
    (19.370, 11.240, 0.000),
    (20.275, 11.640, 0.000),
];

fn x5() -> Vec<Sample> {
    X5.iter()
        .map(|&(wall, playback, avsync)| Sample {
            wall,
            playback,
            avsync,
            speed: 1.0,
            dropped: 0.0,
        })
        .collect()
}

#[test]
fn the_real_x5_is_too_slow_a_few_seconds_after_it_falls_behind() {
    let mut w = Window::default();
    let (slow_at, fine_before) = feed(&mut w, &x5());
    assert!(fine_before, "it keeps up at first");
    let slow_at = slow_at.expect("the X5 falls behind at 0.44x");
    // It falls behind at about 6.6 s.
    assert!(slow_at <= 10.6, "too slow after {slow_at} s");
    // Its rate alone is enough, without the audio-video offset.
    let mut w = Window::default();
    let no_offset: Vec<Sample> = x5()
        .into_iter()
        .map(|s| Sample { avsync: 0.0, ..s })
        .collect();
    assert!(feed(&mut w, &no_offset).0.is_some_and(|t| t <= 11.5));
}

#[test]
fn a_file_slow_from_the_start_is_too_slow_within_a_few_seconds() {
    let mut w = Window::default();
    let (slow_at, fine_before) = feed(&mut w, &steady(0.0, 0.0, 10.0, 0.45, 0.45));
    assert!(!fine_before);
    assert!(slow_at.is_some_and(|t| t <= 4.5), "{slow_at:?}");
}

#[test]
fn a_window_keeps_only_the_readings_it_needs() {
    let mut w = Window::default();
    assert_eq!(
        feed(&mut w, &steady(0.0, 0.0, 600.0, 0.25, 1.0)),
        (None, true)
    );
    assert!(
        w.len() <= (WINDOW / 0.25) as usize + 3,
        "{} readings kept",
        w.len()
    );
}

#[test]
fn a_window_starts_again_after_a_clear_a_gap_or_a_speed_change() {
    let at = |wall: f64, speed: f64| Sample {
        wall,
        playback: wall * speed,
        avsync: 0.0,
        speed,
        dropped: 0.0,
    };
    let mut w = Window::default();
    for t in [0.0, 0.25, 0.5] {
        w.push(at(t, 1.0));
    }
    assert_eq!(w.len(), 3);
    w.clear();
    assert_eq!(w.len(), 0, "a seek, restart or pause clears the window");
    w.push(at(1.0, 1.0));
    w.push(at(1.25, 1.0));
    w.push(at(5.0, 1.0));
    assert_eq!(
        w.len(),
        1,
        "a gap of seconds between readings means a stall: start again"
    );
    w.push(at(5.25, 2.0));
    assert_eq!(w.len(), 1, "another playback speed starts again");
}

#[test]
fn a_seek_in_the_window_starts_a_new_window() {
    let a = Sample {
        wall: 10.0,
        playback: 5.0,
        avsync: 0.0,
        speed: 1.0,
        dropped: 0.0,
    };
    let at = |wall: f64, playback: f64| Sample {
        wall,
        playback,
        ..a
    };
    assert!(continues(&a, &at(10.25, 5.25)));
    assert!(
        continues(&a, &at(10.25, 5.4)),
        "a frame boundary or a late reading is not a seek"
    );
    assert!(!continues(&a, &at(10.25, 9.0)), "forward seek");
    assert!(!continues(&a, &at(10.25, 3.0)), "backward seek");
    assert!(!continues(&a, &at(12.5, 7.5)), "a gap in the readings");
    assert!(
        !continues(
            &a,
            &Sample {
                speed: 2.0,
                ..at(10.25, 5.5)
            }
        ),
        "another speed"
    );
    let counted = Sample { dropped: 40.0, ..a };
    assert!(
        continues(
            &counted,
            &Sample {
                dropped: 52.0,
                ..at(10.25, 5.25)
            }
        ),
        "drops accumulate"
    );
    assert!(
        !continues(
            &counted,
            &Sample {
                dropped: 0.0,
                ..at(10.25, 5.25)
            }
        ),
        "the count went down"
    );

    // Forward: the slow X5 seeked ahead 20 s early on must not count as fast playback.
    let mut w = Window::default();
    let mut r = steady(0.0, 0.0, 1.5, 0.45, 0.45);
    r.extend(steady(1.95, 20.0, 8.0, 0.45, 0.45));
    let (slow_at, fine_before) = feed(&mut w, &r);
    assert!(!fine_before, "a forward seek is not fast playback");
    assert!(slow_at.is_some_and(|t| t <= 6.5), "{slow_at:?}");

    // Backward: a smooth file seeked back near the end of a window is not slow playback.
    let mut w = Window::default();
    let mut r = steady(0.0, 30.0, 3.2, 0.25, 1.0);
    r.extend(steady(3.45, 2.0, 20.0, 0.25, 1.0));
    assert_eq!(feed(&mut w, &r).0, None);
}

/// A smooth window (rate 1.00, avsync 0.04) where `drops(i)` frames drop in the interval ending at
/// reading `i`.
fn with_drops(secs: f64, drops: impl Fn(usize) -> f64) -> Vec<Sample> {
    let mut total = 0.0;
    run(secs, 1.0, 0.04, 1.0)
        .into_iter()
        .enumerate()
        .map(|(i, s)| {
            total += drops(i);
            Sample {
                dropped: total,
                ..s
            }
        })
        .collect()
}

#[test]
fn dropped_frames_in_every_interval_are_too_slow_even_when_the_clock_is_fine() {
    // The Osmo 360: about 11 frames a second, clock and audio in step.
    assert_eq!(
        judge(&with_drops(4.0, |i| if i == 0 { 0.0 } else { 3.0 })),
        Verdict::TooSlow
    );
}

#[test]
fn one_burst_of_drops_in_a_smooth_window_is_fine() {
    // A shader compile dropping 8 frames at once.
    assert_eq!(
        judge(&with_drops(4.0, |i| if i == 10 { 8.0 } else { 0.0 })),
        Verdict::Fine
    );
    assert_eq!(
        judge(&with_drops(4.0, |i| if i == 10 || i == 11 {
            4.0
        } else {
            0.0
        })),
        Verdict::Fine
    );
}

#[test]
fn a_smooth_file_is_never_too_slow() {
    let mut w = Window::default();
    // Cold first open: the clock stands still until the first frame at 1.6 s.
    let mut r: Vec<Sample> = (0..7)
        .map(|i| Sample {
            wall: i as f64 * 0.25,
            playback: 0.0,
            avsync: 0.0,
            speed: 1.0,
            dropped: 0.0,
        })
        .collect();
    r.extend(steady(1.75, 0.04, 10.0, 0.25, 1.0));
    // A one-second hiccup (another program, a shader compile) with the audio running on.
    let hiccup_from = r.last().unwrap().wall;
    for i in 1..=4 {
        let t = i as f64 * 0.25;
        r.push(Sample {
            wall: hiccup_from + t,
            playback: 10.04,
            avsync: t,
            speed: 1.0,
            dropped: 0.0,
        });
    }
    r.extend(steady(hiccup_from + 1.25, 11.3, 10.0, 0.25, 1.0));
    // Readings every 0.3-0.45 s (a busy event loop), at 30 fps playback steps.
    let mut wall = r.last().unwrap().wall;
    let mut playback = r.last().unwrap().playback;
    for i in 0..60 {
        let step = [0.3, 0.45, 0.35][i % 3];
        wall += step;
        playback = ((playback + step) * 30.0).floor() / 30.0;
        r.push(Sample {
            wall,
            playback,
            avsync: 0.01,
            speed: 1.0,
            dropped: 0.0,
        });
    }
    assert_eq!(feed(&mut w, &r).0, None);

    // After a pause or a speed change the player clears the window; a speed change that went
    // unseen starts a new one by itself.
    let last = *r.last().unwrap();
    let fast: Vec<Sample> = steady(last.wall + 0.25, last.playback, 10.0, 0.25, 2.0)
        .into_iter()
        .map(|s| Sample { speed: 2.0, ..s })
        .collect();
    assert_eq!(feed(&mut w, &fast).0, None);
}

#[test]
fn a_file_too_slow_for_its_speed_setting_is_too_slow() {
    let mut w = Window::default();
    let r: Vec<Sample> = steady(0.0, 0.0, 6.0, 0.25, 1.0)
        .into_iter()
        .map(|s| Sample { speed: 2.0, ..s })
        .collect();
    assert!(feed(&mut w, &r).0.is_some());
}
