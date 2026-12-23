//! The track of a slider.

use super::Rect;

/// Chapters closer to an end of the track, or to each other, than this share of it make no gap.
const TICK_MIN: f32 = 0.001;

/// Where `x` is along `track`, 0 to 1.
pub fn fraction_at(track: Rect, x: f32) -> f32 {
    if track.w <= 0.0 {
        0.0
    } else {
        ((x - track.x) / track.w).clamp(0.0, 1.0)
    }
}

/// The pieces of a track cut at `ticks` (the starts of the chapters), as fractions of it.
pub fn track_segments(ticks: &[f32]) -> Vec<(f32, f32)> {
    let mut cuts: Vec<f32> = ticks
        .iter()
        .copied()
        .filter(|t| *t > TICK_MIN && *t < 1.0 - TICK_MIN)
        .collect();
    cuts.sort_by(f32::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() < TICK_MIN);
    let mut segments = Vec::with_capacity(cuts.len() + 1);
    let mut start = 0.0;
    for cut in cuts {
        segments.push((start, cut));
        start = cut;
    }
    segments.push((start, 1.0));
    segments
}

#[cfg(test)]
mod tests;
