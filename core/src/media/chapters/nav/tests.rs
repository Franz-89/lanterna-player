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

#[test]
fn exactly_three_seconds_into_a_chapter_goes_to_the_previous_one() {
    assert_eq!(step_target(&STARTS, 63.0, false), Some(0));
    assert_eq!(step_target(&STARTS, 63.001, false), Some(1));
}

#[test]
fn a_hair_before_a_start_already_counts_as_inside_for_jumps() {
    assert_eq!(playing_at(&STARTS, 59.95), Some(1));
    assert_eq!(playing_at(&STARTS, 59.949), Some(0));
    assert_eq!(playing_at(&[10.0], 2.0), Some(0));
    assert_eq!(playing_at(&[], 2.0), None);
    assert_eq!(step_target(&STARTS, 59.96, true), Some(2));
}
