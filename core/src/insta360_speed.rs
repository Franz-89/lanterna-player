//! Decides whether this PC plays an Insta360 file in real time, from samples of mpv's playback
//! clock taken just after playback started.
//!
//! The decoder statistics (`decoder-frame-drop-count`, `container-fps`) do not exist while a
//! `lavfi-complex` graph is active, so the decision uses what does: the playback time against the
//! wall clock and `avsync`.
//!
//! Measured on the development PC (Radeon RX 6700 XT, test window, gpu-next):
//!
//! | file | playback speed | audio-video offset after 4 s / 20 s |
//! |---|---|---|
//! | ONE RS pair 3072² 24 fps (smooth) | 0.98-1.00 | 0.00 s / 0.00 s |
//! | X5, two HEVC 3840² tracks at 25 fps | 0.45-0.49 | over 1 s / grows to 6 s |
//! | X3 pair 5760x2880 29.97 fps (borderline on this PC) | 0.92-0.96 | 0.08 s / 0.9 s |
//!
//! Playback is too slow when it advances at less than 0.85 of real time, or when the audio is more
//! than half a second away from the picture. The X5 is far past both; a smooth file stays at 1.0 and
//! 0 s. `frame-drop-count` is not used: the X3 drops about 20 frames a second while still advancing
//! at 0.95x (display-side drops), so it would flag files that play acceptably. A start-up hiccup
//! cannot flag a smooth file because the first [`SETTLE`] seconds are ignored and the window is
//! [`WINDOW`] seconds long. The rate is measured against the playback speed setting, so at 2x a file
//! that plays smoothly at 2x is fine, and one the PC can play at 1x but not at 2x counts as too slow.

/// Wall-clock seconds after playback (re)started that are not measured: the first frames after a
/// start, seek or unpause include buffering and shader work.
pub(crate) const SETTLE: f64 = 0.5;
/// Wall-clock seconds measured after the settle time.
pub(crate) const WINDOW: f64 = 3.0;
/// Playback advancing slower than this fraction of the wall clock (times the speed) is too slow.
const MIN_RATE: f64 = 0.85;
/// Longest wall-clock gap between two readings of one window (readings come every 0.25 s).
const MAX_GAP: f64 = 1.0;
/// An audio-video offset above this (seconds), averaged over the last second, is too slow.
const MAX_AVSYNC: f64 = 0.5;

/// One reading, taken while the file plays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Sample {
    /// Wall clock, seconds from any fixed point.
    pub wall: f64,
    /// mpv's `playback-time` (seconds).
    pub playback: f64,
    /// mpv's `avsync` (seconds; 0 when there is no audio).
    pub avsync: f64,
    /// The playback speed setting.
    pub speed: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Not enough playing time measured yet.
    Wait,
    /// The PC keeps up.
    Fine,
    /// The PC cannot play in real time.
    TooSlow,
}

/// Whether `new` can join a window that ends with `last`: same playback speed, and no gap that means
/// playback stalled (a pause that went unseen, a system sleep) rather than ran slowly.
pub(crate) fn continues(last: &Sample, new: &Sample) -> bool {
    last.speed == new.speed && new.wall - last.wall <= MAX_GAP
}

/// `samples` are the readings since playback last (re)started, oldest first.
pub(crate) fn judge(samples: &[Sample]) -> Verdict {
    let (Some(first), Some(last)) = (samples.first(), samples.last()) else { return Verdict::Wait };
    if last.wall - first.wall < SETTLE + WINDOW {
        return Verdict::Wait;
    }
    // Measured from the first reading after the settle time.
    let Some(base) = samples.iter().find(|s| s.wall - first.wall >= SETTLE) else { return Verdict::Wait };
    let elapsed = last.wall - base.wall;
    if elapsed < WINDOW * 0.9 {
        return Verdict::Wait;
    }
    let speed = if last.speed > 0.0 { last.speed } else { 1.0 };
    let rate = (last.playback - base.playback) / elapsed / speed;
    let recent: Vec<f64> = samples.iter().filter(|s| last.wall - s.wall <= 1.0).map(|s| s.avsync.abs()).collect();
    let offset = recent.iter().sum::<f64>() / recent.len() as f64;
    if rate < MIN_RATE || offset > MAX_AVSYNC {
        Verdict::TooSlow
    } else {
        Verdict::Fine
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
}
