//! Small helpers shared by the modules (mirrors the parts of windows/src/platform/util.rs that are not Win32).

/// `mm:ss`, or `h:mm:ss` from one hour on. Negative and non-finite values show as zero.
pub fn fmt_time(secs: f64) -> String {
    let t = if secs.is_finite() && secs > 0.0 {
        secs as u64
    } else {
        0
    };
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60)
    } else {
        format!("{:02}:{:02}", t / 60, t % 60)
    }
}

/// A name safe for a file: characters other files cannot hold become `_`, at most 60 characters.
pub fn sanitize_file_name(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| {
            if "<>:\"/\\|?*".contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.').to_string();
    trimmed
        .chars()
        .take(60)
        .collect::<String>()
        .trim()
        .to_string()
}

/// The size of a picture as it is shown: width and height swap for a quarter turn (`rotation` in
/// degrees clockwise).
pub fn rotated_size(size: (u32, u32), rotation: u32) -> (u32, u32) {
    if matches!(rotation % 360, 90 | 270) {
        (size.1, size.0)
    } else {
        size
    }
}

#[cfg(test)]
mod tests;
