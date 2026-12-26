use super::*;

fn cue(start: f64, end: f64, text: &str) -> Cue {
    Cue::new(start, end, text)
}

fn line(start: f64, end: f64, text: &str, translation: Option<&str>) -> Line {
    Line {
        start,
        end,
        text: text.into(),
        translation: translation.map(str::to_string),
    }
}

fn translations(lines: &[Line]) -> Vec<Option<&str>> {
    lines.iter().map(|l| l.translation.as_deref()).collect()
}

/// Two phrases, only the first translated.
fn two() -> Vec<Line> {
    vec![
        line(1.0, 2.0, "Hello.", Some("Ciao.")),
        line(3.0, 4.5, "Bye.", None),
    ]
}

#[test]
fn a_translation_goes_under_its_line() {
    let original = [cue(1.0, 2.0, "Hello."), cue(3.0, 4.5, "Bye.")];
    // Times that differ by what a rounded timestamp can.
    let translated = [cue(1.001, 1.999, "Ciao."), cue(3.0, 4.5, "Addio.")];
    assert_eq!(
        join(&original, &translated),
        [
            line(1.0, 2.0, "Hello.", Some("Ciao.")),
            line(3.0, 4.5, "Bye.", Some("Addio.")),
        ]
    );
    // Two phrases over the same times keep their own, in order.
    let original = [cue(1.0, 2.0, "Yes."), cue(1.0, 2.0, "No.")];
    let translated = [cue(1.0, 2.0, "Sì."), cue(1.0, 2.0, "No!")];
    assert_eq!(
        translations(&join(&original, &translated)),
        [Some("Sì."), Some("No!")]
    );
}

#[test]
fn a_line_without_translation_stays_alone() {
    let original = [
        cue(1.0, 2.0, "One."),
        cue(3.0, 4.0, "Two."),
        cue(5.0, 6.0, "Three."),
    ];
    // Another start, another end, and a translation of no line.
    let translated = [
        cue(0.0, 0.5, "Zero."),
        cue(1.002, 2.0, "Uno."),
        cue(3.0, 4.002, "Due."),
        cue(5.0, 6.0, "Tre."),
    ];
    assert_eq!(
        translations(&join(&original, &translated)),
        [None, None, Some("Tre.")]
    );
    assert_eq!(translations(&join(&original, &[])), [None, None, None]);
    assert!(join(&[], &translated).is_empty());
}

#[test]
fn an_untranslated_copy_is_not_shown_twice() {
    let original = [cue(1.0, 2.0, "OK."), cue(3.0, 4.0, "Bye.")];
    let translated = [cue(1.0, 2.0, " OK. "), cue(3.0, 4.0, "  ")];
    assert_eq!(translations(&join(&original, &translated)), [None, None]);
}

#[test]
fn the_line_stays_current_in_a_silence() {
    let lines = two();
    for (position, current) in [(1.0, 0), (1.5, 0), (2.5, 0), (3.0, 1), (99.0, 1)] {
        assert_eq!(line_at(&lines, position), Some(current), "{position}");
    }
}

/// A seek to the start of a line may stop a packet before it: 23 ms for AAC, 93 ms for FLAC.
#[test]
fn a_seek_that_stops_just_before_a_line_makes_it_current() {
    let lines = two();
    for early in [0.023, 0.093] {
        assert_eq!(line_at(&lines, 3.0 - early), Some(1), "{early}");
    }
    assert_eq!(line_at(&lines, 2.85), Some(0));
}

#[test]
fn nothing_is_current_before_the_first_line() {
    assert_eq!(line_at(&two(), 0.85), None);
    assert_eq!(line_at(&two(), f64::NAN), None);
    assert_eq!(line_at(&[], 1.0), None);
}

#[test]
fn text_has_no_times() {
    assert_eq!(to_txt(&two(), false), "Hello.\nBye.\n");
    assert_eq!(to_txt(&two(), true), "Hello.\nCiao.\n\nBye.\n");
    assert_eq!(to_txt(&[], false), "");
    assert_eq!(to_txt(&[], true), "");
    assert_eq!(to_srt(&[], true), "");
}

#[test]
fn srt_carries_the_translation_as_a_second_line() {
    assert_eq!(
        to_srt(&two(), true),
        "1\n00:00:01,000 --> 00:00:02,000\nHello.\nCiao.\n\n\
         2\n00:00:03,000 --> 00:00:04,500\nBye.\n\n"
    );
    assert_eq!(
        to_srt(&two(), false),
        "1\n00:00:01,000 --> 00:00:02,000\nHello.\n\n\
         2\n00:00:03,000 --> 00:00:04,500\nBye.\n\n"
    );
}

#[test]
fn a_line_break_inside_a_phrase_does_not_break_the_format() {
    let lines = [line(1.0, 2.0, "Hello\n\nthere.", Some("Ciao\r\na\rte.\n"))];
    assert_eq!(to_txt(&lines, true), "Hello there.\nCiao a te.\n");
    assert_eq!(
        to_srt(&lines, true),
        "1\n00:00:01,000 --> 00:00:02,000\nHello there.\nCiao a te.\n\n"
    );
}

#[test]
fn an_empty_part_does_not_end_a_cue_early() {
    let lines = [
        line(1.0, 2.0, "\n", Some("Ciao.")),
        line(3.0, 4.0, "Bye.", Some("")),
    ];
    assert_eq!(
        to_srt(&lines, true),
        "1\n00:00:01,000 --> 00:00:02,000\nCiao.\n\n\
         2\n00:00:03,000 --> 00:00:04,000\nBye.\n\n"
    );
}

#[test]
fn a_dash_is_kept() {
    let lines = join(
        &[cue(1.0, 2.0, "- Who? - Me.")],
        &[cue(1.0, 2.0, "- Chi? - Io.")],
    );
    assert_eq!(to_txt(&lines, true), "- Who? - Me.\n- Chi? - Io.\n");
    assert!(to_srt(&lines, true).contains("\n- Who? - Me.\n- Chi? - Io.\n"));
}
