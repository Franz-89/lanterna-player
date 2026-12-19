//! Byte ranges and the probe-zone rules for live streams (pure, unit tested).

use super::*;

/// A parsed `Range` header (single range).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RangeSpec {
    /// `a-`
    From(u64),
    /// `a-b` (inclusive, `b >= a`)
    FromTo(u64, u64),
    /// `-n`
    Suffix(u64),
}

/// Parses `bytes=...`. Several ranges: the first one is used. Anything invalid: `None` (the
/// caller then ignores the header and answers 200 with the whole resource, as RFC 9110 allows).
pub(crate) fn parse_range(value: &str) -> Option<RangeSpec> {
    let v = value.trim();
    let (unit, rest) = v.split_once('=')?;
    if !unit.trim().eq_ignore_ascii_case("bytes") {
        return None;
    }
    let first = rest.split(',').next()?.trim();
    let (a, b) = first.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    match (a.is_empty(), b.is_empty()) {
        (true, true) => None,
        (true, false) => Some(RangeSpec::Suffix(b.parse().ok()?)),
        (false, true) => Some(RangeSpec::From(a.parse().ok()?)),
        (false, false) => {
            let (a, b): (u64, u64) = (a.parse().ok()?, b.parse().ok()?);
            if b < a {
                None
            } else {
                Some(RangeSpec::FromTo(a, b))
            }
        }
    }
}

/// Resolves a range against a resource of `total` bytes: inclusive `(first, last)`, or `None`
/// when unsatisfiable (416).
pub(crate) fn resolve_range(spec: RangeSpec, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    match spec {
        RangeSpec::From(a) if a < total => Some((a, total - 1)),
        RangeSpec::FromTo(a, b) if a < total => Some((a, b.min(total - 1))),
        RangeSpec::Suffix(n) if n > 0 => Some((total.saturating_sub(n), total - 1)),
        _ => None,
    }
}

/// Start byte of a live request: `None` = unsatisfiable. The end of the range is ignored for live
/// streams (the answer always runs to the estimated end).
pub(crate) fn live_start(range: Option<RangeSpec>, est_len: u64) -> Option<(u64, bool)> {
    match range {
        None => Some((0, false)),
        Some(RangeSpec::From(a)) | Some(RangeSpec::FromTo(a, _)) => {
            (a < est_len).then_some((a, true))
        }
        Some(RangeSpec::Suffix(n)) => {
            (n > 0 && est_len > 0).then(|| (est_len.saturating_sub(n), true))
        }
    }
}

/// True when a live request starts within the last 1 % of the estimated length.
pub(crate) fn is_tail_probe(start: u64, est_len: u64) -> bool {
    est_len > 0 && start.saturating_mul(100) >= est_len.saturating_mul(99)
}

/// True when a live request starts in the last part of the stream, where the TV probes the end.
pub(crate) fn is_probe_zone(start: u64, est_len: u64) -> bool {
    est_len > 0 && start.saturating_mul(100) >= est_len.saturating_mul(PROBE_ZONE_PERCENT)
}

/// Whether a request for byte `start` is the answer to a seek that Lanterna sent to `hint_t`: its byte
/// position is within [`HINT_MATCH_PERCENT`] of where that time maps.
pub(crate) fn hint_matches(hint_t: f64, duration: f64, est_len: u64, start: u64) -> bool {
    if duration <= 0.0 || est_len == 0 {
        return false;
    }
    let hinted = hint_t.clamp(0.0, duration) / duration * est_len as f64;
    (start as f64 - hinted).abs() <= est_len as f64 * HINT_MATCH_PERCENT / 100.0
}

/// Maps a start byte to a time. A hint younger than [`HINT_WINDOW`] (`hint_age`) wins.
pub(crate) fn offset_to_time(
    duration: f64,
    est_len: u64,
    start: u64,
    hint: Option<(f64, Duration)>,
) -> f64 {
    if let Some((t, age)) = hint
        && age < HINT_WINDOW
    {
        return t.max(0.0);
    }
    if est_len == 0 {
        return 0.0;
    }
    (duration * start as f64 / est_len as f64).clamp(0.0, duration.max(0.0))
}
