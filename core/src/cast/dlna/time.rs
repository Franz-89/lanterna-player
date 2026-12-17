//! UPnP time strings (`H:MM:SS[.fff]`).

/// `H:MM:SS.mmm`, as used by the `duration` attribute of a DIDL-Lite `res`.
pub fn format_duration(secs: f64) -> String {
    let ms = (secs.max(0.0) * 1000.0).round() as u64;
    format!("{}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// `H:MM:SS` (whole seconds, rounded down), as used by `Seek` with `REL_TIME`.
pub fn format_rel_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// Parses `H:MM:SS` with an optional fraction (`.fff` or `.F0/F1`, the fraction form is truncated).
/// Empty text, `NOT_IMPLEMENTED` and anything else that is not a time give `None`.
pub fn parse_time(s: &str) -> Option<f64> {
    let s = s.trim().trim_start_matches('+');
    if s.is_empty() || s.starts_with('-') {
        return None;
    }
    let mut it = s.split(':');
    let (h, m, sec) = (it.next()?, it.next()?, it.next()?);
    if it.next().is_some() {
        return None;
    }
    let sec = sec.split('/').next()?;
    let h: u64 = h.parse().ok()?;
    let m: u64 = m.parse().ok()?;
    let sec: f64 = sec.parse().ok()?;
    if !sec.is_finite() || sec < 0.0 {
        return None;
    }
    Some(h as f64 * 3600.0 + m as f64 * 60.0 + sec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(format_duration(3725.5), "1:02:05.500");
        assert_eq!(format_duration(0.0), "0:00:00.000");
        assert_eq!(format_duration(-3.0), "0:00:00.000");
        assert_eq!(format_rel_time(3725.9), "1:02:05");
        assert_eq!(format_rel_time(59.0), "0:00:59");
    }

    #[test]
    fn parses() {
        assert_eq!(parse_time("00:03:00"), Some(180.0));
        assert_eq!(parse_time("1:02:05.500"), Some(3725.5));
        assert_eq!(parse_time(" 0:00:01.25 "), Some(1.25));
        assert_eq!(parse_time("0:00:10.5/2"), Some(10.5));
        assert_eq!(parse_time("NOT_IMPLEMENTED"), None);
        assert_eq!(parse_time(""), None);
        assert_eq!(parse_time("-0:00:05"), None);
        assert_eq!(parse_time("12:34"), None);
        assert_eq!(parse_time("0:xx:05"), None);
    }
}
