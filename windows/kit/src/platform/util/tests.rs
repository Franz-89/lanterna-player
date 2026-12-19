use super::*;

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
