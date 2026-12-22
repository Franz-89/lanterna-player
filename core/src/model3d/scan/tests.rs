use super::*;

#[test]
fn floats_match_the_standard_parser() {
    for text in [
        "0",
        "-0",
        "1",
        "0.5",
        "-12.25",
        "2.0744220000000002",
        "-52.046509",
        "1e3",
        "1.5E-3",
        "123456789012345678901234",
        "0.000000000000000000000001",
        "7e30",
        "3.4e38",
        ".5",
        "5.",
        "1.17549435e-38",
        "inf",
        "-nan",
    ] {
        let got = parse_f32(text.as_bytes());
        let want = text.parse::<f32>().ok();
        match (got, want) {
            (Some(g), Some(w)) if g.is_nan() || g == w => {
                assert!(w.is_nan() == g.is_nan(), "{text}")
            }
            (Some(g), Some(w)) => {
                let tolerance = w.abs() * 1.2e-7;
                assert!((g - w).abs() <= tolerance, "{text}: {g} vs {w}");
            }
            (g, w) => assert_eq!(g.is_some(), w.is_some(), "{text}"),
        }
    }
    assert!(parse_f32(b"1.5abc").is_none());
    assert!(parse_f32(b"").is_none());
    assert!(parse_f32(b"-").is_none());
    assert!(parse_f32(b"1e").is_none());
}

#[test]
fn integers_have_a_sign_and_a_limit() {
    assert_eq!(parse_i64(b"42"), Some(42));
    assert_eq!(parse_i64(b"-7"), Some(-7));
    assert_eq!(parse_i64(b"+7"), Some(7));
    assert_eq!(parse_i64(b"4x"), None);
    assert_eq!(parse_i64(b""), None);
    assert_eq!(parse_i64(b"1234567890123456789012"), None);
    assert_eq!(Cursor::new(b" 12").int(), Some(12));
    assert_eq!(Cursor::new(b"2147483648").int(), None);
}

#[test]
fn tokens_split_on_any_whitespace_and_report_where_they_are() {
    let mut t = Tokens::new(b"  a\tbb\r\n c ");
    assert_eq!(t.next(), Some(&b"a"[..]));
    assert_eq!(t.position(), 3);
    assert_eq!(t.next(), Some(&b"bb"[..]));
    assert_eq!(t.next(), Some(&b"c"[..]));
    assert_eq!(t.next(), None);
    assert_eq!(line_of(b"a\nb\nc", 4), 3);
}
