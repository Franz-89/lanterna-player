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
//! `insta360::open`), the X5 holds 1.00 with no dropped frames. The check still matters for PCs whose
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
    let Some(base) = base_index(samples) else {
        return Verdict::Wait;
    };
    let window = &samples[base..];
    let Some(last) = window.last() else {
        return Verdict::Wait;
    };
    let speed = if last.speed > 0.0 { last.speed } else { 1.0 };
    let pairs = || window.windows(2).filter(|p| p[1].wall > p[0].wall);
    let rates = pairs()
        .map(|p| (p[1].playback - p[0].playback) / (p[1].wall - p[0].wall) / speed)
        .collect();
    let intervals = pairs().count();
    let dropping = pairs().filter(|p| p[1].dropped > p[0].dropped).count();
    let offsets = window.iter().map(|s| s.avsync.abs()).collect();
    let (Some(rate), Some(offset)) = (median(rates), median(offsets)) else {
        return Verdict::Wait;
    };
    if rate < MIN_RATE
        || offset > MAX_AVSYNC
        || dropping as f64 > intervals as f64 * MAX_DROP_INTERVALS
    {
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
mod tests;
