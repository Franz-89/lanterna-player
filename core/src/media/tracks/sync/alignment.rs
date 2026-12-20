use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::AtomicBool;

use alass_core::{NoProgressHandler, ProgressHandler, TimePoint, TimeSpan, standard_scoring};

use super::{Correction, MAX_TIMELINE, Progress, SyncError, check_stop};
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
        return Err(SyncError::Unreliable);
    }
    let max_ratio = FPS[FPS.len() - 1] / FPS[0];
    let start = (first / max_ratio - MAX_SHIFT).max(0.0);
    let end = (last * max_ratio + MAX_SHIFT).min(duration);
    if end - start < 8.0 {
        return Err(SyncError::Unreliable);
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
    if !(MIN_CUES..=MAX_SPANS).contains(&speech.len())
        || !(MIN_CUES..=MAX_SPANS).contains(&cues.len())
    {
        return Err(SyncError::Unreliable);
    }
    let reference: Vec<_> = speech.iter().map(|&(a, b)| span(a, b)).collect();
    let scaled = |ratio: f64| -> Vec<_> {
        cues.iter()
            .map(|cue| span(cue.start * ratio - start, cue.end * ratio - start))
            .collect()
    };
    let mut best = (1.0, 0.0);
    for (i, ratio) in ratios().enumerate() {
        check_stop(stop)?;
        let (shift, score) = alass_core::align_nosplit(
            &reference,
            &scaled(ratio),
            standard_scoring,
            NoProgressHandler,
        );
        // Prefer leaving the rate alone when the improvement amounts to a tie.
        let score = if ratio == 1.0 { score * 1.01 } else { score };
        if score > best.1 && shift.as_i64().unsigned_abs() <= (MAX_SHIFT * 1000.0) as u64 {
            best = (ratio, score);
        }
        progress(65 + (i * 13 / 20) as u8);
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
                last: 78,
            },
        )
    }));
    let (deltas, _) = match result {
        Ok(result) => result,
        Err(e) if e.is::<Cancelled>() => return Err(SyncError::Cancelled),
        Err(e) => resume_unwind(e),
    };
    check_stop(stop)?;
    let mut corrected = Vec::with_capacity(cues.len());
    let mut changes = Vec::with_capacity(cues.len());
    let mut splits = 0;
    let mut previous_shift = None;
    for (cue, delta) in cues.iter().zip(deltas) {
        let shift = delta.as_i64() as f64 / 1000.0;
        if shift.abs() > MAX_SHIFT {
            return Err(SyncError::Unreliable);
        }
        let a = cue.start * ratio + shift;
        let b = cue.end * ratio + shift;
        if a < -0.5 || b > duration + 0.5 || b.min(duration) <= a.max(0.0) {
            return Err(SyncError::Unreliable);
        }
        if previous_shift.is_some_and(|previous: f64| (previous - shift).abs() > 0.75) {
            splits += 1;
        }
        previous_shift = Some(shift);
        corrected.push(Cue::new(a.max(0.0), b.min(duration), &cue.text));
        changes.push(((a - cue.start) * 1000.0).round() as i64);
    }
    if splits > (cues.len() / 30).clamp(2, 12) || !plausible(&corrected, speech, start) {
        return Err(SyncError::Unreliable);
    }
    corrected.sort_by(|a, b| a.start.total_cmp(&b.start));
    changes.sort_unstable();
    let correction = Correction {
        shift_ms: changes[changes.len() / 2],
        variable: changes[changes.len() - 1] - changes[0] > 250,
    };
    Ok((corrected, correction))
}

/// Require speech support across the beginning, middle, and end, including when a cut is proposed.
fn plausible(cues: &[Cue], speech: &[(f64, f64)], start: f64) -> bool {
    let supported = |cue: &Cue| {
        let a = cue.start - start;
        let b = cue.end - start;
        let index = speech.partition_point(|&(_, end)| end <= a);
        let overlap = speech[index..]
            .iter()
            .take_while(|&&(begin, _)| begin < b)
            .map(|&(begin, end)| b.min(end) - a.max(begin))
            .sum::<f64>();
        overlap >= 0.35 * (b - a)
    };
    let third = cues.len() / 3;
    [&cues[..third], &cues[third..2 * third], &cues[2 * third..]]
        .into_iter()
        .all(|group| group.iter().filter(|cue| supported(cue)).count() * 5 >= group.len() * 3)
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
        let percent = 78 + (21 * self.step / self.steps).clamp(0, 21) as u8;
        if percent != self.last {
            self.last = percent;
            (self.progress)(percent);
        }
    }
}

#[cfg(test)]
mod tests;
