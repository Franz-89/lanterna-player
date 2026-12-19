use super::*;

#[test]
fn formats_times() {
    assert_eq!(fmt_time(0.0), "00:00");
    assert_eq!(fmt_time(59.9), "00:59");
    assert_eq!(fmt_time(61.0), "01:01");
    assert_eq!(fmt_time(3600.0), "1:00:00");
    assert_eq!(fmt_time(3725.4), "1:02:05");
    assert_eq!(fmt_time(-5.0), "00:00");
    assert_eq!(fmt_time(f64::NAN), "00:00");
}

#[test]
fn rect_geometry() {
    let r = Rect::new(10.0, 20.0, 30.0, 40.0);
    assert!(r.contains(10.0, 20.0) && !r.contains(40.0, 20.0));
    assert_eq!(r.center(), (25.0, 40.0));
    assert_eq!(r.inflate(2.0, 3.0), Rect::new(8.0, 17.0, 34.0, 46.0));
}

#[test]
fn wide_strings_end_with_nul() {
    assert_eq!(wide("ab"), vec![97, 98, 0]);
    assert_eq!(utf16("é"), vec![0xE9]);
}
