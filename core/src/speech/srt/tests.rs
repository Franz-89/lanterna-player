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
    assert_eq!(
        cues,
        vec![
            Cue::new(1.0, 2.5, "Hello\nthere"),
            Cue::new(3.0, 4.0, "Bye")
        ]
    );
}

#[test]
fn parses_without_blank_lines_or_indexes() {
    let text = "1\n00:00:01,000 --> 00:00:02,000\nOne\n2\n00:00:03,000 --> 00:00:04,000 X1:10\nTwo\n00:00:05,000 --> 00:00:06,000\nThree";
    let cues = parse(text);
    assert_eq!(
        cues.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
        ["One", "Two", "Three"]
    );
    assert_eq!(cues[1].end, 4.0);
}

#[test]
fn keeps_a_number_that_is_the_text_of_a_cue() {
    let cues = parse("1\n00:00:01,000 --> 00:00:02,000\n42\n\n");
    assert_eq!(cues, vec![Cue::new(1.0, 2.0, "42")]);
}

#[test]
fn drops_empty_and_backwards_cues_and_survives_garbage() {
    assert!(
        parse("1\n00:00:05,000 --> 00:00:01,000\nx\n\n2\n00:00:01,000 --> 00:00:02,000\n\n")
            .is_empty()
    );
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
    let new = vec![
        Cue::new(11.0, 13.0, " hello "),
        Cue::new(5.0, 6.0, "Mid"),
        Cue::new(11.0, 12.0, "Other voice"),
    ];
    let merged = merge(existing, new);
    let texts: Vec<_> = merged.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts, ["First", "Mid", "Hello", "Other voice"]);
}

#[test]
fn merge_keeps_same_text_that_does_not_overlap() {
    let merged = merge(
        vec![Cue::new(0.0, 1.0, "No")],
        vec![Cue::new(1.0, 2.0, "No")],
    );
    assert_eq!(merged.len(), 2);
}
