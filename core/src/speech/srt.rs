//! A minimal SRT model: parse (tolerant), write and merge.

/// One subtitle: times in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

impl Cue {
    pub fn new(start: f64, end: f64, text: impl Into<String>) -> Self {
        Self { start, end, text: text.into() }
    }
}

/// `HH:MM:SS,mmm`; negative or non-finite times are written as zero.
pub fn format_timestamp(secs: f64) -> String {
    let ms = if secs.is_finite() && secs > 0.0 { (secs * 1000.0).round() as u64 } else { 0 };
    format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// `HH:MM:SS,mmm`, `HH:MM:SS.mmm` or `MM:SS,mmm` to seconds.
pub fn parse_timestamp(text: &str) -> Option<f64> {
    let text = text.trim().replace(',', ".");
    let parts: Vec<&str> = text.split(':').collect();
    let (h, m, s) = match parts[..] {
        [h, m, s] => (h.parse::<f64>().ok()?, m.parse::<f64>().ok()?, s),
        [m, s] => (0.0, m.parse::<f64>().ok()?, s),
        _ => return None,
    };
    let s: f64 = s.parse().ok()?;
    let total = h * 3600.0 + m * 60.0 + s;
    (total.is_finite() && total >= 0.0 && s < 60.0 && m < 60.0).then_some(total)
}

fn parse_time_line(line: &str) -> Option<(f64, f64)> {
    let (a, b) = line.split_once("-->")?;
    // Anything after the end time (positions like `X1:100`) is ignored.
    let b = b.split_whitespace().next()?;
    Some((parse_timestamp(a)?, parse_timestamp(b)?))
}

/// Parses SRT text. Tolerates a BOM, CRLF, missing blank lines and missing or odd indexes; cues
/// with no text or a negative length are dropped.
pub fn parse(text: &str) -> Vec<Cue> {
    let text = text.trim_start_matches('\u{feff}');
    let mut cues: Vec<Cue> = Vec::new();
    let mut current: Option<(f64, f64, Vec<&str>)> = None;
    let mut finish = |current: &mut Option<(f64, f64, Vec<&str>)>| {
        if let Some((start, end, lines)) = current.take() {
            let body = lines.join("\n").trim().to_string();
            if !body.is_empty() && end >= start {
                cues.push(Cue { start, end, text: body });
            }
        }
    };
    for line in text.lines() {
        let line = line.trim_end();
        if let Some((start, end)) = parse_time_line(line) {
            // A bare number right before the time line is the index of this cue.
            if let Some((_, _, lines)) = current.as_mut()
                && lines.last().is_some_and(|l| !l.is_empty() && l.trim().bytes().all(|b| b.is_ascii_digit()))
            {
                lines.pop();
            }
            finish(&mut current);
            current = Some((start, end, Vec::new()));
        } else if line.trim().is_empty() {
            finish(&mut current);
        } else if let Some((_, _, lines)) = current.as_mut() {
            lines.push(line);
        }
    }
    finish(&mut current);
    cues
}

/// Writes cues as SRT with `\n` line ends and indexes from 1.
pub fn write(cues: &[Cue]) -> String {
    let mut out = String::new();
    for (i, cue) in cues.iter().enumerate() {
        out.push_str(&format!("{}\n{} --> {}\n{}\n\n", i + 1, format_timestamp(cue.start), format_timestamp(cue.end), cue.text));
    }
    out
}

fn same_text(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Inserts `new` into `existing`, sorted by start. A new cue is dropped when a cue with the same
/// text and an overlapping time range is already there (a chunk redone over covered time).
pub fn merge(existing: Vec<Cue>, new: Vec<Cue>) -> Vec<Cue> {
    let mut all = existing;
    let old_len = all.len();
    for cue in new {
        let duplicate = all.iter().any(|c| same_text(&c.text, &cue.text) && c.start < cue.end && cue.start < c.end);
        if !duplicate {
            all.push(cue);
        }
    }
    if all.len() > old_len {
        all.sort_by(|a, b| a.start.total_cmp(&b.start));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_round_trip() {
        assert_eq!(format_timestamp(3661.5), "01:01:01,500");
        assert_eq!(format_timestamp(-1.0), "00:00:00,000");
        assert_eq!(format_timestamp(f64::NAN), "00:00:00,000");
        assert_eq!(parse_timestamp("01:01:01,500"), Some(3661.5));
        assert_eq!(parse_timestamp("00:02.250"), Some(2.25));
        assert_eq!(parse_timestamp("1:2"), Some(62.0));
        assert_eq!(parse_timestamp("00:00:61,000"), None);
        assert_eq!(parse_timestamp("abc"), None);
    }

    #[test]
    fn parses_bom_crlf_and_multiline_cues() {
        let text = "\u{feff}1\r\n00:00:01,000 --> 00:00:02,500\r\nHello\r\nthere\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\nBye\r\n";
        let cues = parse(text);
        assert_eq!(cues, vec![Cue::new(1.0, 2.5, "Hello\nthere"), Cue::new(3.0, 4.0, "Bye")]);
    }

    #[test]
    fn parses_without_blank_lines_or_indexes() {
        let text = "1\n00:00:01,000 --> 00:00:02,000\nOne\n2\n00:00:03,000 --> 00:00:04,000 X1:10\nTwo\n00:00:05,000 --> 00:00:06,000\nThree";
        let cues = parse(text);
        assert_eq!(cues.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["One", "Two", "Three"]);
        assert_eq!(cues[1].end, 4.0);
    }

    #[test]
    fn keeps_a_number_that_is_the_text_of_a_cue() {
        let cues = parse("1\n00:00:01,000 --> 00:00:02,000\n42\n\n");
        assert_eq!(cues, vec![Cue::new(1.0, 2.0, "42")]);
    }

    #[test]
    fn drops_empty_and_backwards_cues_and_survives_garbage() {
        assert!(parse("1\n00:00:05,000 --> 00:00:01,000\nx\n\n2\n00:00:01,000 --> 00:00:02,000\n\n").is_empty());
        assert!(parse("hello\nworld").is_empty());
        assert!(parse("").is_empty());
    }

    #[test]
    fn write_then_parse_is_identity() {
        let cues = vec![Cue::new(0.0, 1.234, "a\nb"), Cue::new(61.0, 62.0, "c")];
        let text = write(&cues);
        assert!(text.starts_with("1\n00:00:00,000 --> 00:00:01,234\na\nb\n\n2\n"));
        assert_eq!(parse(&text), cues);
    }

    #[test]
    fn merge_sorts_and_drops_overlapping_duplicates() {
        let existing = vec![Cue::new(10.0, 12.0, "Hello"), Cue::new(0.0, 2.0, "First")];
        let new = vec![Cue::new(11.0, 13.0, " hello "), Cue::new(5.0, 6.0, "Mid"), Cue::new(11.0, 12.0, "Other voice")];
        let merged = merge(existing, new);
        let texts: Vec<_> = merged.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["First", "Mid", "Hello", "Other voice"]);
    }

    #[test]
    fn merge_keeps_same_text_that_does_not_overlap() {
        let merged = merge(vec![Cue::new(0.0, 1.0, "No")], vec![Cue::new(1.0, 2.0, "No")]);
        assert_eq!(merged.len(), 2);
    }
}
