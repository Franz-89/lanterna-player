use super::*;

#[test]
fn formats() {
    assert_eq!(format_duration(3725.5), "1:02:05.500");
    assert_eq!(format_duration(0.0), "0:00:00.000");
    assert_eq!(format_duration(-3.0), "0:00:00.000");
    assert_eq!(format_rel_time(3725.9), "1:02:05");
    assert_eq!(format_rel_time(59.0), "0:00:59");
}

#[test]
fn parses() {
    assert_eq!(parse_time("00:03:00"), Some(180.0));
    assert_eq!(parse_time("1:02:05.500"), Some(3725.5));
    assert_eq!(parse_time(" 0:00:01.25 "), Some(1.25));
    assert_eq!(parse_time("0:00:10.5/2"), Some(10.5));
    assert_eq!(parse_time("NOT_IMPLEMENTED"), None);
    assert_eq!(parse_time(""), None);
    assert_eq!(parse_time("-0:00:05"), None);
    assert_eq!(parse_time("12:34"), None);
    assert_eq!(parse_time("0:xx:05"), None);
}
