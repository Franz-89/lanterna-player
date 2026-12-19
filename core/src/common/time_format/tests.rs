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
