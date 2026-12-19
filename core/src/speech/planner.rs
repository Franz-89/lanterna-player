//! Chooses the next chunk of audio to recognize, always ahead of the playback position.

use super::srt::Cue;

/// Length of a chunk, seconds.
pub const CHUNK_SECS: f64 = 30.0;
/// How far ahead of the position the generator works first, seconds.
pub const LOOKAHEAD_SECS: f64 = 300.0;
/// Start this far before the position so the line being shown is not missed.
pub const BACKTRACK_SECS: f64 = 2.0;
/// Gaps shorter than this count as covered.
pub const GAP_EPS: f64 = 0.25;

#[derive(Debug, Clone, Copy)]
pub struct PlanRequest<'a> {
    pub position: f64,
    pub duration: f64,
    /// Ranges already done, seconds.
    pub covered: &'a [(f64, f64)],
    /// The chunk being recognized right now, if any.
    pub in_flight: Option<(f64, f64)>,
    pub chunk_len: f64,
    pub lookahead: f64,
    /// Once everything ahead is done, go on from the start of the file.
    pub complete_whole_file: bool,
}

impl<'a> PlanRequest<'a> {
    pub fn new(position: f64, duration: f64, covered: &'a [(f64, f64)]) -> Self {
        Self { position, duration, covered, in_flight: None, chunk_len: CHUNK_SECS, lookahead: LOOKAHEAD_SECS, complete_whole_file: true }
    }
}

/// Sorts and joins ranges that overlap or are closer than `tolerance`; invalid ranges are dropped.
pub fn merge_ranges(mut ranges: Vec<(f64, f64)>, tolerance: f64) -> Vec<(f64, f64)> {
    ranges.retain(|(s, e)| s.is_finite() && e.is_finite() && e > s);
    ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (s, e) in ranges {
        match out.last_mut() {
            Some(last) if s <= last.1 + tolerance => last.1 = last.1.max(e),
            _ => out.push((s, e)),
        }
    }
    out
}

/// First time at or after `from` not inside `blocked` (merged, sorted), if before `duration`.
fn first_uncovered(blocked: &[(f64, f64)], from: f64, duration: f64) -> Option<f64> {
    let mut p = from;
    for &(s, e) in blocked {
        if e <= p {
            continue;
        }
        if s <= p + GAP_EPS {
            p = e;
        } else {
            break;
        }
    }
    (p < duration - GAP_EPS).then_some(p)
}

fn chunk_at(blocked: &[(f64, f64)], p: f64, duration: f64, chunk_len: f64) -> (f64, f64) {
    let mut end = (p + chunk_len).min(duration);
    let next_block = blocked.iter().map(|r| r.0).find(|&s| s > p);
    match next_block {
        Some(s) if s < end => end = s,
        // A scrap of less than a second would be left over: take it now.
        _ if duration - end < 1.0 => end = duration,
        _ => {}
    }
    (p, end)
}

/// The next `(start, end)` to generate, or `None` when the lookahead window is covered (and the
/// whole file too when `complete_whole_file`) or nothing is left.
pub fn next_chunk(req: &PlanRequest) -> Option<(f64, f64)> {
    let duration = req.duration;
    if !(duration.is_finite() && duration > 0.0) || req.chunk_len.is_nan() || req.chunk_len <= 0.0 {
        return None;
    }
    let mut blocked = req.covered.to_vec();
    blocked.extend(req.in_flight);
    let blocked = merge_ranges(blocked, GAP_EPS);
    let position = if req.position.is_finite() { req.position.clamp(0.0, duration) } else { 0.0 };
    let from = (position - BACKTRACK_SECS).max(0.0);
    let window_end = position + req.lookahead;
    let start = match first_uncovered(&blocked, from, duration) {
        Some(p) if p < window_end => Some(p),
        _ if req.complete_whole_file => first_uncovered(&blocked, 0.0, duration),
        _ => None,
    }?;
    Some(chunk_at(&blocked, start, duration, req.chunk_len))
}

/// Turns the segments of a chunk (times relative to the chunk) into cues on the media timeline:
/// shifted by `chunk_start` and clipped to `[chunk_start, chunk_end]`. Chunks are cut exactly at
/// their boundaries without overlap; a segment crossing one is cut, and what falls outside or
/// is shorter than 50 ms after clipping is dropped.
pub fn clip_to_chunk(segments: Vec<Cue>, chunk_start: f64, chunk_end: f64) -> Vec<Cue> {
    segments
        .into_iter()
        .filter_map(|mut cue| {
            cue.start = (cue.start + chunk_start).max(chunk_start);
            cue.end = (cue.end + chunk_start).min(chunk_end);
            (cue.end - cue.start >= 0.05).then_some(cue)
        })
        .collect()
}

#[cfg(test)]
mod tests;
