//! Small helpers shared by the modules (mirrors the parts of windows/src/util.rs that are not Win32).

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_sanitised() {
        assert_eq!(sanitize_file_name("a:b/c*d?"), "a_b_c_d_");
        assert_eq!(sanitize_file_name("  film.  "), "film");
        assert_eq!(sanitize_file_name(&"x".repeat(100)).len(), 60);
        assert_eq!(sanitize_file_name(""), "");
    }

    #[test]
    fn formats_times() {
        assert_eq!(fmt_time(0.0), "00:00");
        assert_eq!(fmt_time(59.9), "00:59");
        assert_eq!(fmt_time(3600.0), "1:00:00");
        assert_eq!(fmt_time(3725.4), "1:02:05");
        assert_eq!(fmt_time(-5.0), "00:00");
        assert_eq!(fmt_time(f64::NAN), "00:00");
    }
}
