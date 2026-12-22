use super::*;

#[test]
fn widget_sits_top_right_below_the_header() {
    let r = rect(1000.0, 46.0);
    let d = theme::ORIENT_SIZE;
    assert_eq!((r.w, r.h), (d, d));
    assert_eq!(r.y, (46.0 + theme::ORIENT_MARGIN).round());
    assert_eq!(r.x, (1000.0 - d - theme::ORIENT_MARGIN).round());
    assert!(r.contains(r.x + d / 2.0, r.y + d / 2.0));
    assert!(!r.contains(r.x - 1.0, r.y + 5.0));
    assert!(!r.contains(r.x + d + 1.0, r.y + 5.0));
}
