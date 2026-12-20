use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::AtomicBool;

use alass_core::{
    NoProgressHandler, ProgressHandler, TimeDelta, TimePoint, TimeSpan, overlap_scoring,
    standard_scoring,
};

use super::{Correction, MAX_TIMELINE, Progress, Refusal, SyncError, check_stop};
use crate::speech::srt::Cue;

const FPS: [f64; 5] = [24_000.0 / 1001.0, 24.0, 25.0, 30_000.0 / 1001.0, 30.0];
const MAX_SHIFT: f64 = 90.0;
const MIN_CUES: usize = 6;
const MAX_SPANS: usize = 30_000;

fn ratios() -> impl Iterator<Item = f64> {
    std::iter::once(1.0).chain(FPS.into_iter().flat_map(|from| {
        FPS.into_iter()
            .filter(move |&to| to != from)
            .map(move |to| from / to)
    }))
}

/// Bound the seek window by the subtitle coverage, allowing the supported speed changes and shifts.
pub(super) fn audio_window(cues: &[Cue], duration: f64) -> Result<(f64, f64), SyncError> {
    let first = cues.first().map_or(0.0, |cue| cue.start);
    let last = cues.iter().map(|cue| cue.end).fold(0.0, f64::max);
    if !(0.0..=MAX_TIMELINE).contains(&duration)
        || !(MIN_CUES..=MAX_SPANS).contains(&cues.len())
        || last > MAX_TIMELINE
        || last - first < 8.0
    {
        return Err(Refusal::CueRange.into());
    }
    let max_ratio = FPS[FPS.len() - 1] / FPS[0];
    let start = (first / max_ratio - MAX_SHIFT).max(0.0);
    let end = (last * max_ratio + MAX_SHIFT).min(duration);
    if end - start < 8.0 {
        return Err(Refusal::CueRange.into());
    }
    Ok((start, end))
}

fn span(start: f64, end: f64) -> TimeSpan {
    let point = |s: f64| TimePoint::from((s * 1000.0).round() as i64);
    TimeSpan::new(point(start), point(end))
}

pub(super) fn align(
    cues: &[Cue],
    speech: &[(f64, f64)],
    start: f64,
    duration: f64,
    stop: &AtomicBool,
    progress: &Progress,
) -> Result<(Vec<Cue>, Correction), SyncError> {
    check_stop(stop)?;
    if !(MIN_CUES..=MAX_SPANS).contains(&speech.len()) {
        return Err(Refusal::NoSpeech.into());
    }
    if !(MIN_CUES..=MAX_SPANS).contains(&cues.len()) {
        return Err(Refusal::CueRange.into());
    }
    let reference: Vec<_> = speech.iter().map(|&(a, b)| span(a, b)).collect();
    let scaled = |ratio: f64| -> Vec<_> {
        cues.iter()
            .map(|cue| span(cue.start * ratio - start, cue.end * ratio - start))
            .collect()
    };
    let mut best = (1.0, f64::NEG_INFINITY);
    for (i, ratio) in ratios().enumerate() {
        check_stop(stop)?;
        let (shift, _) = alass_core::align_nosplit(
            &reference,
            &scaled(ratio),
            overlap_scoring,
            NoProgressHandler,
        );
        let shift = shift.as_i64() as f64 / 1000.0;
        if shift.abs() <= MAX_SHIFT {
            let intervals = cues
                .iter()
                .map(|cue| (cue.start * ratio + shift, cue.end * ratio + shift));
            let (support, nearby) = speech_support(intervals, speech, start);
            // Compare fractions of cues rather than the raw ALASS score, which changes with cue length.
            let score = support - nearby + if ratio == 1.0 { 0.01 } else { 0.0 };
            if score > best.1 {
                best = (ratio, score);
            }
        }
        progress(70 + (i * 14 / 20) as u8);
    }
    let ratio = best.0;
    let list = scaled(ratio);
    let result = catch_unwind(AssertUnwindSafe(|| {
        alass_core::align(
            &reference,
            &list,
            7.0,
            Some(1.0),
            standard_scoring,
            AlignProgress {
                stop,
                progress,
                steps: 1,
                step: 0,
                last: 84,
            },
        )
    }));
    let (deltas, _) = match result {
        Ok(result) => result,
        Err(e) if e.is::<Cancelled>() => return Err(SyncError::Cancelled),
        Err(e) => resume_unwind(e),
    };
    check_stop(stop)?;
    let split = corrected(cues, deltas.into_iter(), ratio, speech, start, duration);
    if split.is_ok() {
        return split;
    }
    // Effects and music can pull individual cuts away from a reliable whole-track offset.
    let (shift, _) =
        alass_core::align_nosplit(&reference, &list, standard_scoring, NoProgressHandler);
    check_stop(stop)?;
    corrected(
        cues,
        std::iter::repeat(shift),
        ratio,
        speech,
        start,
        duration,
    )
    .or(split)
}

fn corrected(
    cues: &[Cue],
    deltas: impl Iterator<Item = TimeDelta>,
    ratio: f64,
    speech: &[(f64, f64)],
    start: f64,
    duration: f64,
) -> Result<(Vec<Cue>, Correction), SyncError> {
    let mut corrected = Vec::with_capacity(cues.len());
    let mut changes = Vec::with_capacity(cues.len());
    let mut splits = 0;
    let mut outside = 0;
    let mut previous_shift = None;
    for (cue, delta) in cues.iter().zip(deltas) {
        let shift = delta.as_i64() as f64 / 1000.0;
        if shift.abs() > MAX_SHIFT {
            return Err(Refusal::PoorMatch.into());
        }
        let a = cue.start * ratio + shift;
        let b = cue.end * ratio + shift;
        let empty = b.min(duration) <= a.max(0.0);
        if empty || a < -0.5 || b > duration + 0.5 {
            outside += 1;
        }
        if empty {
            continue;
        }
        if previous_shift.is_some_and(|previous: f64| (previous - shift).abs() > 0.75) {
            splits += 1;
        }
        previous_shift = Some(shift);
        corrected.push(Cue::new(a.max(0.0), b.min(duration), &cue.text));
        changes.push(((a - cue.start) * 1000.0).round() as i64);
    }
    log::debug!(
        "subtitle sync: ratio {ratio:.6}, {splits} splits, {outside}/{} out-of-range cues",
        cues.len()
    );
    if outside > cues.len() / 20 || corrected.len() < MIN_CUES {
        return Err(Refusal::CueRange.into());
    }
    if splits > (cues.len() / 30).clamp(2, 12) || !plausible(&corrected, speech, start) {
        return Err(Refusal::PoorMatch.into());
    }
    corrected.sort_by(|a, b| a.start.total_cmp(&b.start));
    changes.sort_unstable();
    let correction = Correction {
        shift_ms: changes[changes.len() / 2],
        variable: changes[changes.len() - 1] - changes[0] > 250,
        ratio,
    };
    Ok((corrected, correction))
}

/// Sparse cues and long battle scenes can be weak on their own. Require an excess over nearby
/// timings across the file so dense noise and an isolated matching passage do not pass.
fn plausible(cues: &[Cue], speech: &[(f64, f64)], start: f64) -> bool {
    let third = cues.len() / 3;
    let mut evidence = 0;
    let mut support = 0.0;
    let mut nearby = 0.0;
    for group in [&cues[..third], &cues[third..2 * third], &cues[2 * third..]] {
        let (fit, baseline) =
            speech_support(group.iter().map(|cue| (cue.start, cue.end)), speech, start);
        evidence += usize::from(fit - baseline >= 0.035);
        support += fit * group.len() as f64;
        nearby += baseline * group.len() as f64;
    }
    let n = cues.len() as f64;
    log::debug!(
        "subtitle sync: speech support {:.3}, nearby {:.3}, matching thirds {evidence}/3",
        support / n,
        nearby / n
    );
    evidence >= 2 && support / n >= 0.20 && (support - nearby) / n >= 0.06
}

/// Mean fraction of each cue covered by speech at this fit and at nearby, displaced timings.
fn speech_support(
    intervals: impl Iterator<Item = (f64, f64)>,
    speech: &[(f64, f64)],
    start: f64,
) -> (f64, f64) {
    const NEARBY: [f64; 6] = [-13.0, -7.0, -3.0, 3.0, 7.0, 13.0];
    let coverage = |a: f64, b: f64| {
        let index = speech.partition_point(|&(_, end)| end <= a);
        let overlap = speech[index..]
            .iter()
            .take_while(|&&(begin, _)| begin < b)
            .map(|&(begin, end)| b.min(end) - a.max(begin))
            .sum::<f64>();
        overlap / (b - a)
    };
    let (mut score, mut nearby, mut count) = (0.0, 0.0, 0);
    for (a, b) in intervals.filter(|(a, b)| b > a) {
        let (a, b) = (a - start, b - start);
        score += coverage(a, b);
        nearby += NEARBY.iter().map(|d| coverage(a + d, b + d)).sum::<f64>();
        count += 1;
    }
    let count = f64::from(count.max(1));
    (score / count, nearby / (count * NEARBY.len() as f64))
}

struct Cancelled;

/// ALASS has an infallible progress callback. Unwind to the wrapper to release its working state
/// immediately on cancellation, without running the panic hook.
struct AlignProgress<'a> {
    stop: &'a AtomicBool,
    progress: &'a Progress,
    steps: i64,
    step: i64,
    last: u8,
}

impl ProgressHandler for AlignProgress<'_> {
    fn init(&mut self, steps: i64) {
        self.steps = steps.max(1);
        self.step = 0;
    }

    fn inc(&mut self) {
        if check_stop(self.stop).is_err() {
            resume_unwind(Box::new(Cancelled));
        }
        self.step += 1;
        let percent = 84 + (15 * self.step / self.steps).clamp(0, 15) as u8;
        if percent != self.last {
            self.last = percent;
            (self.progress)(percent);
        }
    }
}

#[cfg(test)]
mod tests;
