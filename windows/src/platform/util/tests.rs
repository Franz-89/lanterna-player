use super::*;

#[test]
fn unpacks_signed_words() {
    let lp = LPARAM(((-5i16 as u16 as isize) << 16) | (300 & 0xFFFF));
    assert_eq!(point_of(lp), (300, -5));
    assert_eq!(wheel_delta(WPARAM((-120i16 as u16 as usize) << 16)), -120);
    assert_eq!(wheel_delta(WPARAM(120usize << 16)), 120);
}
