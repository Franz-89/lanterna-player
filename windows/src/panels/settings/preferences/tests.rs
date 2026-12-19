use super::*;

#[test]
fn ab_menu_label_follows_the_next_press() {
    assert_eq!(ab_menu_key(AbLoop::Off), Key::MenuRepeatAb);
    assert_eq!(ab_menu_key(AbLoop::Point(83.0)), Key::MenuSetPointB);
    assert_eq!(ab_menu_key(AbLoop::Range(83.0, 130.0)), Key::MenuClearAb);
}

