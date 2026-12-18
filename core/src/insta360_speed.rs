//! Decides whether this PC plays an Insta360 file in real time, from readings of mpv's playback
//! clock taken while the file plays.
//!
//! The decoder statistics (`decoder-frame-drop-count`, `container-fps`) do not exist while a
//! `lavfi-complex` graph is active, so the decision uses what does: the playback time against the
//! wall clock and `avsync`.
//!
//! Measured on the development PC (Radeon RX 6700 XT, release build, gpu-next):
//!
//! | file | playback speed | audio-video offset |
//! |---|---|---|
//! | ONE RS pair 3072² 24 fps (smooth) | 0.98-1.00 | 0.00 s |
//! | X3 pair 5760x2880 29.97 fps | 1.00 | 0.00 s |
//! | X5, two HEVC 3840² tracks at 25 fps | 1.00 at first, then 0.40-0.49 | grows by 0.5 s a second once slow |
//! | Osmo 360, two HEVC Main10 3840² 25 fps, d3d12va-copy | 1.00 | ~0.04 s, but ~11 dropped frames a second |
//!
//! The X5 row is with `d3d11va-copy`; with `d3d12va-copy`, which merged files now use first (see
//! `insta360_open`), the X5 holds 1.00 with no dropped frames. The check still matters for PCs whose
//! GPU decodes slower, and for 10-bit files such as the DJI Osmo 360, where copying and stacking two
//! 10-bit 3840² pictures on the CPU (0.8x in FFmpeg) is slower than decoding them (1.6x).
//!
//! The Osmo 360 row is the case the clock cannot see: mpv keeps the clock and the audio in step by
//! dropping video frames (238 in 21 s, about 45% of the 25 fps), so the playback is choppy while the
//! rate and `avsync` look fine. mpv's `frame-drop-count` does exist while a graph is active, so it
//! is the third signal. Smooth files drop none; the X5 on `d3d11va-copy` dropped about 4 a second.
//!
//! The X5 does not fall behind at once: it plays in real time for the first 3 to 16 seconds (it
//! varied between runs of the same file), then settles at about 0.45x. So the check is not taken once
//! after the start: it runs while the file plays and looks at the last [`WINDOW`] seconds each time.
//!
//! Playback is too slow when, over the window, the typical step of the playback clock (the median
//! between two readings) is less than 0.85 of the wall clock, or the typical audio-video offset is
//! more than half a second. Medians keep a single hiccup (one stalled second, a shader compile) from
//! flagging a smooth file; a file the PC cannot decode in time is slow at every step. It is also too
//! slow when more than half of the window's reading intervals saw a dropped frame: one stall (a shader
//! compile) drops frames in one or two intervals, a PC that cannot keep up drops in nearly every one. The rate is
//! measured against the playback speed setting, so at 2x a file that plays smoothly at 2x is fine, and
//! one the PC can play at 1x but not at 2x counts as too slow.
//!
//! A window holds only readings of uninterrupted playback. It starts again after a start, seek, pause,
//! speed change, a gap in the readings (a stall or a system sleep), and when the playback clock jumps
//! (backwards, or much further than the wall clock allows): mpv reports a seek's target as the
//! playback time while the seek runs, so a seek that went unseen must not count as fast or slow play.

/// Wall-clock seconds after playback (re)started that are not measured: the first frames after a
/// start, seek or unpause include buffering and shader work.
pub(crate) const SETTLE: f64 = 0.5;
/// Wall-clock seconds the verdict looks back over.
pub(crate) const WINDOW: f64 = 3.0;
/// Playback advancing slower than this fraction of the wall clock (times the speed) is too slow.
const MIN_RATE: f64 = 0.85;
/// Longest wall-clock gap between two readings of one window. Readings come every 0.25 s, about
/// every 0.45 s while mpv is busy with a file it cannot keep up with.
const MAX_GAP: f64 = 2.0;
/// More than this fraction of the window's reading intervals with a dropped frame is too slow. The
/// Osmo 360 dropped about 11 frames a second (238 in 21 s, 45% of 25 fps), so nearly every 0.25 s
/// interval had one; smooth files drop none, and one stall touches only one or two intervals.
const MAX_DROP_INTERVALS: f64 = 0.5;
/// An audio-video offset above this (seconds), typical over the window, is too slow.
const MAX_AVSYNC: f64 = 0.5;
/// A playback step back by more than this (seconds) is a seek, not playback.
const MAX_STEP_BACK: f64 = 0.05;
/// A playback step forward of more than twice the wall-clock step (times the speed) plus this
/// (seconds) is a seek, not playback.
const MAX_STEP_AHEAD: f64 = 0.25;

/// One reading, taken while the file plays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Sample {
    /// Wall clock, seconds from any fixed point, taken when the playback time was read.
    pub wall: f64,
    /// mpv's `playback-time` (seconds).
    pub playback: f64,
    /// mpv's `avsync` (seconds; 0 when there is no audio).
    pub avsync: f64,
    /// The playback speed setting.
    pub speed: f64,
    /// mpv's `frame-drop-count`: frames the video output dropped since the file opened (cumulative).
    /// Unlike `decoder-frame-drop-count`, it is available while a lavfi-complex graph is active. When
    /// the read fails the player passes the previous value, or 0.0 for the first reading.
    pub dropped: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Not enough playing time measured yet.
    Wait,
    /// The PC keeps up (so far).
    Fine,
    /// The PC cannot play in real time.
    TooSlow,
}

/// Whether `new` can join a window that ends with `last`: same playback speed, no gap that means
/// playback stalled (a pause that went unseen, a system sleep) rather than ran slowly, and a playback
/// step that real playback can make (not a seek).
pub(crate) fn continues(last: &Sample, new: &Sample) -> bool {
    let wall = new.wall - last.wall;
    let step = new.playback - last.playback;
    last.speed == new.speed
        && (0.0..=MAX_GAP).contains(&wall)
        && step >= -MAX_STEP_BACK
        && step <= wall * new.speed.max(0.0) * 2.0 + MAX_STEP_AHEAD
        // A count going down is a new file or a reset.
        && new.dropped >= last.dropped
}

/// `samples` are the readings of one window, oldest first: the first is where playback (re)started.
/// Judges the last [`WINDOW`] seconds, leaving out the first [`SETTLE`] seconds.
pub(crate) fn judge(samples: &[Sample]) -> Verdict {
    let Some(base) = base_index(samples) else { return Verdict::Wait };
    let window = &samples[base..];
    let Some(last) = window.last() else { return Verdict::Wait };
    let speed = if last.speed > 0.0 { last.speed } else { 1.0 };
    let pairs = || window.windows(2).filter(|p| p[1].wall > p[0].wall);
    let rates = pairs().map(|p| (p[1].playback - p[0].playback) / (p[1].wall - p[0].wall) / speed).collect();
    let intervals = pairs().count();
    let dropping = pairs().filter(|p| p[1].dropped > p[0].dropped).count();
    let offsets = window.iter().map(|s| s.avsync.abs()).collect();
    let (Some(rate), Some(offset)) = (median(rates), median(offsets)) else { return Verdict::Wait };
    if rate < MIN_RATE || offset > MAX_AVSYNC || dropping as f64 > intervals as f64 * MAX_DROP_INTERVALS {
        Verdict::TooSlow
    } else {
        Verdict::Fine
    }
}

/// The reading the window is measured from: the latest one at least [`WINDOW`] seconds before the
/// last reading, when it comes after the settle time.
fn base_index(samples: &[Sample]) -> Option<usize> {
    let (first, last) = (samples.first()?, samples.last()?);
    let i = samples.iter().rposition(|s| s.wall <= last.wall - WINDOW)?;
    (samples[i].wall >= first.wall + SETTLE).then_some(i)
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.retain(|x| x.is_finite());
    v.sort_by(f64::total_cmp);
    let n = v.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => Some(v[n / 2]),
        _ => Some((v[n / 2 - 1] + v[n / 2]) / 2.0),
    }
}

/// The readings of uninterrupted playback since it last (re)started, judged at each new reading.
#[derive(Debug, Default)]
pub(crate) struct Window {
    samples: Vec<Sample>,
}

impl Window {
    /// Starts the window again: after a start, seek, pause or speed change.
    pub(crate) fn clear(&mut self) {
        self.samples.clear();
    }

    /// Adds a reading and judges the window. A reading that cannot follow the previous one (see
    /// [`continues`]) starts a new window.
    pub(crate) fn push(&mut self, s: Sample) -> Verdict {
        if self.samples.last().is_some_and(|l| !continues(l, &s)) {
            self.clear();
        }
        self.samples.push(s);
        // Readings older than the window are not needed again; the first one marks the start.
        if let Some(base) = base_index(&self.samples).filter(|&b| b > 1) {
            self.samples.drain(1..base);
        }
        judge(&self.samples)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.samples.len()
    }
}

#[cfg(test)]
mod tests {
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
                Sample { wall: wall + t, playback: playback + t * rate, avsync: 0.0, speed: 1.0, dropped: 0.0 }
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
        X5.iter().map(|&(wall, playback, avsync)| Sample { wall, playback, avsync, speed: 1.0, dropped: 0.0 }).collect()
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
        let no_offset: Vec<Sample> = x5().into_iter().map(|s| Sample { avsync: 0.0, ..s }).collect();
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
        assert_eq!(feed(&mut w, &steady(0.0, 0.0, 600.0, 0.25, 1.0)), (None, true));
        assert!(w.len() <= (WINDOW / 0.25) as usize + 3, "{} readings kept", w.len());
    }

    #[test]
    fn a_window_starts_again_after_a_clear_a_gap_or_a_speed_change() {
        let at = |wall: f64, speed: f64| Sample { wall, playback: wall * speed, avsync: 0.0, speed, dropped: 0.0 };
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
        assert_eq!(w.len(), 1, "a gap of seconds between readings means a stall: start again");
        w.push(at(5.25, 2.0));
        assert_eq!(w.len(), 1, "another playback speed starts again");
    }

    #[test]
    fn a_seek_in_the_window_starts_a_new_window() {
        let a = Sample { wall: 10.0, playback: 5.0, avsync: 0.0, speed: 1.0, dropped: 0.0 };
        let at = |wall: f64, playback: f64| Sample { wall, playback, ..a };
        assert!(continues(&a, &at(10.25, 5.25)));
        assert!(continues(&a, &at(10.25, 5.4)), "a frame boundary or a late reading is not a seek");
        assert!(!continues(&a, &at(10.25, 9.0)), "forward seek");
        assert!(!continues(&a, &at(10.25, 3.0)), "backward seek");
        assert!(!continues(&a, &at(12.5, 7.5)), "a gap in the readings");
        assert!(!continues(&a, &Sample { speed: 2.0, ..at(10.25, 5.5) }), "another speed");
        let counted = Sample { dropped: 40.0, ..a };
        assert!(continues(&counted, &Sample { dropped: 52.0, ..at(10.25, 5.25) }), "drops accumulate");
        assert!(!continues(&counted, &Sample { dropped: 0.0, ..at(10.25, 5.25) }), "the count went down");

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
                Sample { dropped: total, ..s }
            })
            .collect()
    }

    #[test]
    fn dropped_frames_in_every_interval_are_too_slow_even_when_the_clock_is_fine() {
        // The Osmo 360: about 11 frames a second, clock and audio in step.
        assert_eq!(judge(&with_drops(4.0, |i| if i == 0 { 0.0 } else { 3.0 })), Verdict::TooSlow);
    }

    #[test]
    fn one_burst_of_drops_in_a_smooth_window_is_fine() {
        // A shader compile dropping 8 frames at once.
        assert_eq!(judge(&with_drops(4.0, |i| if i == 10 { 8.0 } else { 0.0 })), Verdict::Fine);
        assert_eq!(judge(&with_drops(4.0, |i| if i == 10 || i == 11 { 4.0 } else { 0.0 })), Verdict::Fine);
    }

    #[test]
    fn a_smooth_file_is_never_too_slow() {
        let mut w = Window::default();
        // Cold first open: the clock stands still until the first frame at 1.6 s.
        let mut r: Vec<Sample> = (0..7).map(|i| Sample { wall: i as f64 * 0.25, playback: 0.0, avsync: 0.0, speed: 1.0, dropped: 0.0 }).collect();
        r.extend(steady(1.75, 0.04, 10.0, 0.25, 1.0));
        // A one-second hiccup (another program, a shader compile) with the audio running on.
        let hiccup_from = r.last().unwrap().wall;
        for i in 1..=4 {
            let t = i as f64 * 0.25;
            r.push(Sample { wall: hiccup_from + t, playback: 10.04, avsync: t, speed: 1.0, dropped: 0.0 });
        }
        r.extend(steady(hiccup_from + 1.25, 11.3, 10.0, 0.25, 1.0));
        // Readings every 0.3-0.45 s (a busy event loop), at 30 fps playback steps.
        let mut wall = r.last().unwrap().wall;
        let mut playback = r.last().unwrap().playback;
        for i in 0..60 {
            let step = [0.3, 0.45, 0.35][i % 3];
            wall += step;
            playback = ((playback + step) * 30.0).floor() / 30.0;
            r.push(Sample { wall, playback, avsync: 0.01, speed: 1.0, dropped: 0.0 });
        }
        assert_eq!(feed(&mut w, &r).0, None);

        // After a pause or a speed change the player clears the window; a speed change that went
        // unseen starts a new one by itself.
        let last = *r.last().unwrap();
        let fast: Vec<Sample> = steady(last.wall + 0.25, last.playback, 10.0, 0.25, 2.0).into_iter().map(|s| Sample { speed: 2.0, ..s }).collect();
        assert_eq!(feed(&mut w, &fast).0, None);
    }

    #[test]
    fn a_file_too_slow_for_its_speed_setting_is_too_slow() {
        let mut w = Window::default();
        let r: Vec<Sample> = steady(0.0, 0.0, 6.0, 0.25, 1.0).into_iter().map(|s| Sample { speed: 2.0, ..s }).collect();
        assert!(feed(&mut w, &r).0.is_some());
    }
}
