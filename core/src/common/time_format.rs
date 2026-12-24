//! Playback times as the apps show them.

fn format_clock_with(seconds: f64, pad_minutes: bool) -> String {
    let t = if seconds.is_finite() && seconds > 0.0 {
        seconds as u64
    } else {
        0
    };
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60)
    } else if pad_minutes {
        format!("{:02}:{:02}", t / 60, t % 60)
    } else {
        format!("{}:{:02}", t / 60, t % 60)
    }
}

/// `mm:ss`, or `h:mm:ss` from one hour on; seconds are floored. Negative and non-finite values show as zero.
pub fn format_clock(seconds: f64) -> String {
    format_clock_with(seconds, true)
}

/// `m:ss`, or `h:mm:ss` from one hour on (no leading zero on the largest unit).
pub fn format_clock_compact(seconds: f64) -> String {
    format_clock_with(seconds, false)
}

#[cfg(test)]
mod tests;
