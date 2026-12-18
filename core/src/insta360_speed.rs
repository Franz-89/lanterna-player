//! Decides whether this PC plays an Insta360 file in real time, from samples of mpv's playback
//! clock taken just after playback started.
//!
//! The decoder statistics (`decoder-frame-drop-count`, `container-fps`) do not exist while a
//! `lavfi-complex` graph is active, so the decision uses what does: the playback time against the
//! wall clock, `avsync`, and `frame-drop-count`.
//!
//! Measured on the development PC (Radeon RX 6700 XT, release behaviour):
//!
//! | file | playback speed | audio ahead | dropped frames |
//! |---|---|---|---|
//! | pairs 2880² / 3072² (smooth) | 0.99-1.00 | under 0.05 s | 0 |
//! | X5, two HEVC 3840² tracks at 25 fps | 0.45-0.49 | grows to 6 s | 200-270 per 24 s (about 35%) |
//!
//! The thresholds sit far from both: 0.85 of real time, half a second of audio-video offset, a tenth
//! of the frames dropped. Any one of them is enough, so a PC that is only a little too slow is not
//! missed, and a smooth one (which stays near 1.0 / 0 s / 0) is never flagged by a start-up hiccup
//! because the first [`SETTLE`] seconds are ignored and the window is [`WINDOW`] seconds long.

/// Wall-clock seconds after playback (re)started that are not measured: the first frames after a
/// start, seek or unpause include buffering and shader work.
pub(crate) const SETTLE: f64 = 0.5;
/// Wall-clock seconds measured after the settle time.
pub(crate) const WINDOW: f64 = 3.0;
/// Playback advancing slower than this fraction of the wall clock (times the speed) is too slow.
const MIN_RATE: f64 = 0.85;
/// An audio-video offset above this (seconds), averaged over the last second, is too slow.
const MAX_AVSYNC: f64 = 0.5;
/// Dropped frames above this fraction of the frames due in the window are too slow.
const MAX_DROP_FRACTION: f64 = 0.10;
/// Frame rate assumed when mpv does not report one.
const DEFAULT_FPS: f64 = 24.0;

/// One reading, taken while the file plays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Sample {
    /// Wall clock, seconds from any fixed point.
    pub wall: f64,
    /// mpv's `playback-time` (seconds).
    pub playback: f64,
    /// mpv's `avsync` (seconds; 0 when there is no audio).
    pub avsync: f64,
    /// mpv's `frame-drop-count`.
    pub drops: i64,
    /// mpv's `estimated-vf-fps` (0 when unknown).
    pub fps: f64,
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
    let fps = if last.fps > 1.0 { last.fps } else { DEFAULT_FPS };
    let due = elapsed * speed * fps;
    let dropped = (last.drops - base.drops).max(0) as f64;
    if rate < MIN_RATE || offset > MAX_AVSYNC || dropped > MAX_DROP_FRACTION * due {
        Verdict::TooSlow
    } else {
        Verdict::Fine
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Samples every 0.25 s for `secs`, with the playback clock advancing at `rate` and the
    /// other readings growing linearly to `avsync_end` and `drops_per_s`.
    fn run(secs: f64, rate: f64, avsync_end: f64, drops_per_s: f64, speed: f64) -> Vec<Sample> {
        let n = (secs / 0.25) as usize;
        (0..=n)
            .map(|i| {
                let t = i as f64 * 0.25;
                Sample {
                    wall: 100.0 + t,
                    playback: 10.0 + t * rate * speed,
                    avsync: avsync_end * t / secs,
                    drops: (drops_per_s * t) as i64,
                    fps: 25.0,
                    speed,
                }
            })
            .collect()
    }

    #[test]
    fn not_enough_samples_wait() {
        assert_eq!(judge(&[]), Verdict::Wait);
        assert_eq!(judge(&run(3.0, 1.0, 0.0, 0.0, 1.0)), Verdict::Wait);
        assert_eq!(judge(&run(3.4, 0.45, 2.0, 8.0, 1.0)), Verdict::Wait);
    }

    #[test]
    fn a_smooth_pair_is_fine() {
        // 19.82 s and 20.04 s of video in 20 s, no drops, audio in step (Task 5 numbers).
        for rate in [0.99, 1.0, 1.002] {
            assert_eq!(judge(&run(4.0, rate, 0.04, 0.0, 1.0)), Verdict::Fine);
        }
        assert_eq!(judge(&run(4.0, 1.0, 0.0, 0.0, 2.0)), Verdict::Fine);
        assert_eq!(judge(&run(4.0, 1.0, 0.0, 0.0, 0.5)), Verdict::Fine);
    }

    #[test]
    fn the_x5_numbers_are_too_slow() {
        // 9.88 s of video in 20 s; or audio 6 s ahead after 24 s; or about 10 drops a second.
        assert_eq!(judge(&run(4.0, 0.49, 0.0, 0.0, 1.0)), Verdict::TooSlow);
        assert_eq!(judge(&run(4.0, 1.0, 1.0, 0.0, 1.0)), Verdict::TooSlow);
        assert_eq!(judge(&run(4.0, 1.0, 0.0, 9.0, 1.0)), Verdict::TooSlow);
        assert_eq!(judge(&run(4.0, 0.45, 1.0, 9.0, 1.0)), Verdict::TooSlow);
    }

    #[test]
    fn each_signal_alone_is_enough_and_small_wobbles_are_not() {
        assert_eq!(judge(&run(4.0, 0.80, 0.0, 0.0, 1.0)), Verdict::TooSlow);
        assert_eq!(judge(&run(4.0, 0.90, 0.1, 1.0, 1.0)), Verdict::Fine);
        assert_eq!(judge(&run(4.0, 1.0, 1.4, 0.0, 1.0)), Verdict::TooSlow);
        assert_eq!(judge(&run(4.0, 1.0, 0.0, 6.0, 1.0)), Verdict::TooSlow);
    }

    #[test]
    fn a_start_up_hiccup_in_the_settle_time_is_ignored() {
        let mut s = run(4.0, 1.0, 0.0, 0.0, 1.0);
        // The first half second: nothing played, many drops, audio far off.
        for x in s.iter_mut().filter(|x| x.wall - 100.0 < 0.5) {
            x.playback = 10.0;
            x.avsync = 3.0;
            x.drops = 20;
        }
        for x in s.iter_mut().filter(|x| x.wall - 100.0 >= 0.5) {
            x.drops = 20;
        }
        assert_eq!(judge(&s), Verdict::Fine);
    }
}
