use super::*;

fn catalog(id: &'static str) -> &'static str {
    assert_eq!(id, "remaining_time");
    "\u{2212}{time}"
}

#[test]
fn the_widest_times_have_the_digits_of_the_length_and_the_sign_of_the_remaining_time() {
    let of = |duration| widest_times(duration, &catalog);
    assert_eq!(of(65.0), ("0:00".into(), "\u{2212}0:00".into()));
    assert_eq!(of(754.0), ("00:00".into(), "\u{2212}00:00".into()));
    assert_eq!(of(36_000.0), ("00:00:00".into(), "\u{2212}00:00:00".into()));
    // Without a length there is no remaining time.
    for unknown in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(of(unknown), ("0:00".into(), "0:00".into()));
    }
}

#[test]
fn rough_widths_count_wide_characters_whole() {
    assert!((rough_width("ab", 10.0) - 12.0).abs() < 1e-4);
    assert!((rough_width("再生", 10.0) - 20.0).abs() < 1e-4);
    assert!((rough_time_width("\u{2212}0:00") - (13.0 + 4.0 * 7.4)).abs() < 1e-4);
    assert_eq!(time_width(30.0), 46.0);
}
