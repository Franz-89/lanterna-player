use super::*;

#[test]
fn widget_sits_top_right_and_is_hit_inside_only() {
    let r = rect_px(1000.0, 1.5);
    let d = theme::ORIENT_SIZE * 1.5;
    assert_eq!(r.w, d);
    assert_eq!(r.y, (theme::ORIENT_MARGIN * 1.5).round());
    assert_eq!(r.x, (1000.0 - d - theme::ORIENT_MARGIN * 1.5).round());
    assert!(hit(r, (r.x + d / 2.0) as i32, (r.y + d / 2.0) as i32));
    assert!(hit(r, r.x as i32, r.y as i32));
    assert!(!hit(r, r.x as i32 - 1, r.y as i32 + 5));
    assert!(!hit(r, (r.x + d) as i32 + 1, r.y as i32 + 5));
    assert!(!hit(r, (r.x + d / 2.0) as i32, (r.y + d) as i32 + 1));
}
