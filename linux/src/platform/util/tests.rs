use super::*;

#[test]
fn a_quarter_turn_swaps_the_shown_size() {
    assert_eq!(rotated_size((1920, 1080), 0), (1920, 1080));
    assert_eq!(rotated_size((1920, 1080), 90), (1080, 1920));
    assert_eq!(rotated_size((1920, 1080), 180), (1920, 1080));
    assert_eq!(rotated_size((1920, 1080), 270), (1080, 1920));
    assert_eq!(rotated_size((0, 0), 90), (0, 0));
}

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
