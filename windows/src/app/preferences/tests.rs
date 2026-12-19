use super::*;

#[test]
fn ab_repeat_sets_points_then_clears() {
    let a = AbLoop::Off.advance(83.0);
    assert_eq!(a, AbLoop::Point(83.0));
    assert_eq!(a.range(), None);
    assert_eq!(a.menu_key(), Key::MenuSetPointB);
    let active = a.advance(130.0);
    assert_eq!(active.range(), Some((83.0, 130.0)));
    assert_eq!(active.menu_key(), Key::MenuClearAb);
    assert_eq!(active.advance(90.0), AbLoop::Off);
}

#[test]
fn ab_repeat_accepts_reverse_points_and_ignores_empty_ranges() {
    let a = AbLoop::Point(9.0);
    assert_eq!(a.advance(4.0), AbLoop::Range(4.0, 9.0));
    assert_eq!(a.advance(9.0), a);
    assert_eq!(a.advance(f64::NAN), a);
    assert_eq!(AbLoop::Off.advance(-1.0), AbLoop::Off);
}
