use super::*;

const STARTS: [f64; 3] = [0.0, 60.0, 120.0];

#[test]
fn index_is_the_last_chapter_started() {
    assert_eq!(index_at(&STARTS, 0.0), Some(0));
    assert_eq!(index_at(&STARTS, 59.9), Some(0));
    assert_eq!(index_at(&STARTS, 60.0), Some(1));
    assert_eq!(index_at(&STARTS, 500.0), Some(2));
    assert_eq!(index_at(&[10.0], 5.0), None);
    assert_eq!(index_at(&[], 5.0), None);
}

#[test]
fn forward_goes_to_the_next_and_stops_after_the_last() {
    assert_eq!(step_target(&STARTS, 10.0, true), Some(1));
    assert_eq!(step_target(&STARTS, 119.9, true), Some(2));
    assert_eq!(step_target(&STARTS, 130.0, true), None);
    assert_eq!(step_target(&[], 0.0, true), None);
}

#[test]
fn back_restarts_after_three_seconds_else_goes_to_the_previous() {
    assert_eq!(step_target(&STARTS, 64.0, false), Some(1));
    assert_eq!(step_target(&STARTS, 62.0, false), Some(0));
    assert_eq!(step_target(&STARTS, 1.0, false), Some(0));
    assert_eq!(step_target(&[], 0.0, false), None);
}

#[test]
fn before_the_first_chapter_counts_as_the_first() {
    assert_eq!(step_target(&[10.0, 50.0], 2.0, true), Some(1));
    assert_eq!(step_target(&[10.0, 50.0], 2.0, false), Some(0));
}

#[test]
fn generic_titles_are_not_shown() {
    assert_eq!(shown_title("  Opening  "), Some("Opening"));
    assert_eq!(shown_title(""), None);
    assert_eq!(shown_title(" Chapter 01 "), None);
}
