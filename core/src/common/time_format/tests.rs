use super::*;

#[test]
fn formats_times() {
    assert_eq!(format_clock(0.0), "00:00");
    assert_eq!(format_clock(59.9), "00:59");
    assert_eq!(format_clock(61.0), "01:01");
    assert_eq!(format_clock(3599.9), "59:59");
    assert_eq!(format_clock(3600.0), "1:00:00");
    assert_eq!(format_clock(3725.4), "1:02:05");
    assert_eq!(format_clock(-5.0), "00:00");
    assert_eq!(format_clock(f64::NAN), "00:00");
    assert_eq!(format_clock(f64::INFINITY), "00:00");
}

#[test]
fn formats_compact_bar_times_without_leading_zero() {
    assert_eq!(format_clock_compact(0.0), "0:00");
    assert_eq!(format_clock_compact(7.9), "0:07");
    assert_eq!(format_clock_compact(50.0), "0:50");
    assert_eq!(format_clock_compact(724.0), "12:04");
    assert_eq!(format_clock_compact(3599.9), "59:59");
    assert_eq!(format_clock_compact(5025.0), "1:23:45");
    assert_eq!(format_clock_compact(-5.0), "0:00");
    assert_eq!(format_clock_compact(f64::NAN), "0:00");
    assert_eq!(format_clock_compact(f64::INFINITY), "0:00");
}
