//! Playback times as the apps show them.

/// `mm:ss`, or `h:mm:ss` from one hour on; seconds are floored. Negative and non-finite values show as zero.
pub fn format_clock(seconds: f64) -> String {
    let t = if seconds.is_finite() && seconds > 0.0 {
        seconds as u64
    } else {
        0
    };
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60)
    } else {
        format!("{:02}:{:02}", t / 60, t % 60)
    }
}

#[cfg(test)]
mod tests;
