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
mod tests {
    use super::*;

    fn plan(position: f64, duration: f64, covered: &[(f64, f64)]) -> Option<(f64, f64)> {
        next_chunk(&PlanRequest { complete_whole_file: false, ..PlanRequest::new(position, duration, covered) })
    }

    #[test]
    fn starts_at_the_position_with_a_two_second_backtrack() {
        assert_eq!(plan(0.0, 600.0, &[]), Some((0.0, 30.0)));
        assert_eq!(plan(100.0, 600.0, &[]), Some((98.0, 128.0)));
    }

    #[test]
    fn continues_after_what_is_covered() {
        assert_eq!(plan(0.0, 600.0, &[(0.0, 30.0)]), Some((30.0, 60.0)));
        assert_eq!(plan(100.0, 600.0, &[(90.0, 130.0)]), Some((130.0, 160.0)));
    }

    #[test]
    fn chunk_ends_where_the_next_covered_range_starts() {
        assert_eq!(plan(0.0, 600.0, &[(0.0, 10.0), (25.0, 40.0)]), Some((10.0, 25.0)));
    }

    #[test]
    fn a_seek_into_an_uncovered_area_restarts_there() {
        let covered = [(0.0, 300.0)];
        assert_eq!(plan(1000.0, 3600.0, &covered), Some((998.0, 1028.0)));
    }

    #[test]
    fn stops_when_the_lookahead_is_covered() {
        assert_eq!(plan(0.0, 3600.0, &[(0.0, 300.0)]), None);
        assert_eq!(plan(0.0, 3600.0, &[(0.0, 299.0)]), Some((299.0, 329.0)));
    }

    #[test]
    fn stops_at_the_end_and_takes_the_last_scrap() {
        assert_eq!(plan(0.0, 100.0, &[(0.0, 100.0)]), None);
        assert_eq!(plan(0.0, 100.0, &[(0.0, 99.9)]), None);
        assert_eq!(plan(0.0, 30.5, &[]), Some((0.0, 30.5)));
        assert_eq!(plan(90.0, 100.0, &[]), Some((88.0, 100.0)));
    }

    #[test]
    fn in_flight_is_not_planned_twice() {
        let req = PlanRequest { in_flight: Some((0.0, 30.0)), complete_whole_file: false, ..PlanRequest::new(0.0, 600.0, &[]) };
        assert_eq!(next_chunk(&req), Some((30.0, 60.0)));
    }

    #[test]
    fn completes_the_file_from_the_start_only_when_asked() {
        let covered = [(98.0, 600.0)];
        let mut req = PlanRequest::new(100.0, 600.0, &covered);
        assert_eq!(next_chunk(&req), Some((0.0, 30.0)));
        req.complete_whole_file = false;
        assert_eq!(next_chunk(&req), None);
        // The two seconds before a covered start are still cut as a short chunk.
        let covered = [(100.0, 600.0)];
        assert_eq!(plan(100.0, 600.0, &covered), Some((98.0, 100.0)));
        let covered = [(0.0, 600.0)];
        assert_eq!(next_chunk(&PlanRequest::new(100.0, 600.0, &covered)), None);
    }

    #[test]
    fn bad_input_gives_nothing() {
        assert_eq!(plan(0.0, 0.0, &[]), None);
        assert_eq!(plan(0.0, f64::NAN, &[]), None);
        assert_eq!(plan(f64::NAN, 100.0, &[]), Some((0.0, 30.0)));
        assert_eq!(plan(500.0, 100.0, &[]), Some((98.0, 100.0)));
        let req = PlanRequest { chunk_len: 0.0, ..PlanRequest::new(0.0, 100.0, &[]) };
        assert_eq!(next_chunk(&req), None);
    }

    #[test]
    fn merge_ranges_joins_overlaps_and_near_neighbours() {
        let merged = merge_ranges(vec![(10.0, 20.0), (0.0, 5.0), (5.1, 8.0), (19.0, 25.0), (f64::NAN, 1.0), (3.0, 3.0)], 0.25);
        assert_eq!(merged, vec![(0.0, 8.0), (10.0, 25.0)]);
    }

    #[test]
    fn clip_shifts_and_cuts_at_the_chunk_edges() {
        let segments = vec![Cue::new(-0.5, 2.0, "a"), Cue::new(28.0, 33.0, "b"), Cue::new(31.0, 32.0, "c"), Cue::new(29.99, 30.5, "d")];
        let cues = clip_to_chunk(segments, 60.0, 90.0);
        let got: Vec<_> = cues.iter().map(|c| (c.start, c.end, c.text.as_str())).collect();
        assert_eq!(got, [(60.0, 62.0, "a"), (88.0, 90.0, "b")]);
    }
}
