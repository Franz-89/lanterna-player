use super::*;

#[test]
fn unpacks_signed_words() {
    let lp = LPARAM(((-5i16 as u16 as isize) << 16) | (300 & 0xFFFF));
    assert_eq!(point_of(lp), (300, -5));
    assert_eq!(wheel_delta(WPARAM((-120i16 as u16 as usize) << 16)), -120);
    assert_eq!(wheel_delta(WPARAM(120usize << 16)), 120);
}

#[test]
fn small_wheel_reports_add_up_to_whole_notches() {
    let mut rest = WheelRest::default();
    let total: i32 = (0..24).map(|_| rest.push(10)).sum();
    assert_eq!(total, 2);
    assert_eq!(rest.push(120), 1);
    assert_eq!(rest.push(-240), -2);
}

#[test]
fn a_change_of_wheel_direction_drops_the_rest() {
    let mut rest = WheelRest::default();
    assert_eq!(rest.push(10), 0);
    assert_eq!(rest.push(-10), 0);
    // The +10 was dropped: 11 more of -10 are needed to reach a notch.
    let total: i32 = (0..11).map(|_| rest.push(-10)).sum();
    assert_eq!(total, -1);
}
