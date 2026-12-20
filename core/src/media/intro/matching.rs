//! Looking for a marked stretch in another recording: every shared hash votes for the time
//! difference between the two, and a clear winner is the intro; the matches per second then say
//! where it starts and ends.

use super::fingerprint::{FPS, Fingerprint};

/// Hashes found more often than this in the target say nothing about where they belong.
const MAX_HITS: usize = 50;
/// Votes needed: at least this many, and this share of the mark's hashes.
const MIN_VOTES: usize = 60;
const MIN_VOTE_SHARE: f64 = 0.03;
/// The winner must have this many times the votes of the best offset away from it.
const MIN_LEAD: usize = 8;
/// Bins around the winner that do not count as "another offset".
const SECOND_EXCLUDE: usize = 8;
/// A second is part of the intro when it has this share of the median matches per second.
const GOOD_SHARE: f64 = 0.2;
const MIN_GOOD: f64 = 3.0;
/// Gaps up to this many seconds inside the intro are bridged.
const BRIDGE_SECS: f64 = 4.0;
/// The start is moved this much earlier; the end this much later, as the density window covers
/// anchor times only.
const START_MARGIN: f64 = 0.5;
const END_MARGIN: f64 = 1.0;

/// Where a mark lies in another recording, in seconds of that recording.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Found {
    pub start: f64,
    pub end: f64,
    /// Votes of the winning offset.
    pub votes: u32,
    /// The matched stretch is under 60 % of the mark: the start may be too late.
    pub partial: bool,
}

/// The result of the vote.
struct Vote {
    /// Target frame minus mark frame.
    offset: i64,
    votes: usize,
    second: usize,
    /// Mark frames of the hashes that voted for the winner.
    matched: Vec<u32>,
}

fn vote(mark: &Fingerprint, target: &Fingerprint) -> Option<Vote> {
    let mut index: Vec<(u32, u32)> = target
        .hashes
        .iter()
        .copied()
        .zip(target.times.iter().copied())
        .collect();
    index.sort_unstable();
    let mut pairs: Vec<(i64, u32)> = Vec::new();
    for (&hash, &time) in mark.hashes.iter().zip(&mark.times) {
        let low = index.partition_point(|&(h, _)| h < hash);
        let high = index.partition_point(|&(h, _)| h <= hash);
        if high - low > MAX_HITS {
            continue;
        }
        pairs.extend(
            index[low..high]
                .iter()
                .map(|&(_, t)| (i64::from(t) - i64::from(time), time)),
        );
    }
    let low = pairs.iter().map(|p| p.0).min()?;
    let high = pairs.iter().map(|p| p.0).max()?;
    let mut hist = vec![0usize; (high - low) as usize + 1];
    for &(delta, _) in &pairs {
        hist[(delta - low) as usize] += 1;
    }
    // Votes of a bin count the bins next to it too: the frames of two recordings do not line up.
    let smooth: Vec<usize> = (0..hist.len())
        .map(|i| {
            hist[i]
                + i.checked_sub(1).map_or(0, |j| hist[j])
                + hist.get(i + 1).copied().unwrap_or(0)
        })
        .collect();
    let (best, &votes) = smooth
        .iter()
        .enumerate()
        .max_by_key(|&(i, &v)| (v, std::cmp::Reverse(i)))?;
    let second = smooth
        .iter()
        .enumerate()
        .filter(|&(i, _)| i.abs_diff(best) > SECOND_EXCLUDE)
        .map(|(_, &v)| v)
        .max()
        .unwrap_or(0);
    let offset = best as i64 + low;
    let matched = pairs
        .iter()
        .filter(|p| (p.0 - offset).abs() <= 1)
        .map(|p| p.1)
        .collect();
    Some(Vote {
        offset,
        votes,
        second,
        matched,
    })
}

/// Looks for the stretch `mark` (whose frames start at 0) in `target`. `None` unless the vote is
/// clear. `mark_secs` is the length of the marked stretch.
pub fn locate(mark: &Fingerprint, mark_secs: f64, target: &Fingerprint) -> Option<Found> {
    let vote = vote(mark, target)?;
    let needed = MIN_VOTES.max((MIN_VOTE_SHARE * mark.len() as f64).ceil() as usize);
    if vote.votes < needed || vote.votes < MIN_LEAD * vote.second {
        return None;
    }
    let frames = (mark_secs * FPS).ceil() as usize + 1;
    let (first, last) = extent(&vote.matched, frames)?;
    let offset = vote.offset as f64;
    let start = ((offset + first as f64) / FPS - START_MARGIN).max(0.0);
    let end = (offset + last as f64) / FPS + END_MARGIN;
    if end <= start {
        return None;
    }
    Some(Found {
        start,
        end,
        votes: vote.votes as u32,
        partial: end - start < 0.6 * mark_secs,
    })
}

/// First and last frame of the dense run of matches (mark frames). A second is good when its
/// matches reach a share of the median over the seconds that have any; gaps are bridged; the run
/// with most matches wins.
fn extent(matched: &[u32], frames: usize) -> Option<(usize, usize)> {
    let mut hist = vec![0u32; frames + 1];
    for &t in matched {
        if let Some(slot) = hist.get_mut(t as usize) {
            *slot += 1;
        }
    }
    let window = FPS as usize;
    let radius = window / 2;
    let counts: Vec<f64> = (0..hist.len())
        .map(|i| {
            let from = i.saturating_sub(radius);
            let to = (i + window - radius).min(hist.len());
            hist[from..to].iter().sum::<u32>() as f64
        })
        .collect();
    let mut nonzero: Vec<f64> = counts.iter().copied().filter(|&c| c > 0.0).collect();
    if nonzero.is_empty() {
        return None;
    }
    nonzero.sort_by(f64::total_cmp);
    let mid = nonzero.len() / 2;
    let median = if nonzero.len() % 2 == 1 {
        nonzero[mid]
    } else {
        (nonzero[mid - 1] + nonzero[mid]) / 2.0
    };
    let threshold = MIN_GOOD.max(GOOD_SHARE * median);
    let good: Vec<usize> = (0..counts.len())
        .filter(|&i| counts[i] >= threshold)
        .collect();
    if good.is_empty() {
        return None;
    }
    let bridge = (BRIDGE_SECS * FPS) as usize;
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut from = good[0];
    for pair in good.windows(2) {
        if pair[1] - pair[0] > bridge {
            runs.push((from, pair[0]));
            from = pair[1];
        }
    }
    runs.push((from, *good.last()?));
    runs.into_iter()
        .max_by_key(|&(a, b)| (hist[a..=b].iter().sum::<u32>(), std::cmp::Reverse(a)))
}
