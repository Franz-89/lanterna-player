use super::bytes::*;
use super::*;
use std::io::Cursor;

#[test]
fn integers_are_read_in_both_orders_and_never_past_the_end() {
    let b = [1, 2, 3, 4, 5, 6, 7, 8];
    assert_eq!(be16(&b, 0), Some(0x0102));
    assert_eq!(Endian::Little.u16(&b, 0), Some(0x0201));
    assert_eq!(be32(&b, 4), Some(0x0506_0708));
    assert_eq!(le32(&b, 4), Some(0x0807_0605));
    assert_eq!(be64(&b, 0), Some(0x0102_0304_0506_0708));
    assert_eq!(Endian::Little.u64(&b, 0), Some(0x0807_0605_0403_0201));
    assert_eq!(be_i32(&[0xFF, 0xFF, 0xFF, 0xFE], 0), Some(-2));
    assert_eq!(be32(&b, 5), None);
    assert_eq!(be16(&b, 7), None);
    assert_eq!(be32(&b, usize::MAX), None);
    assert_eq!(Endian::Big.u64(&b, 1), None);
}

#[test]
fn reads_stay_inside_the_file() {
    let mut r = Cursor::new(vec![7u8; 16]);
    assert_eq!(read_at(&mut r, 4, 4, 16), Some(vec![7; 4]));
    assert_eq!(read_at(&mut r, 14, 4, 16), None);
    assert_eq!(read_at(&mut r, u64::MAX, 2, 16), None);
    assert_eq!(read_at(&mut r, 0, u64::MAX, 16), None);
}

#[test]
fn integers_are_written_in_both_orders_and_read_back() {
    for order in [Endian::Big, Endian::Little] {
        assert_eq!(order.u16(&order.u16_bytes(0xABCD), 0), Some(0xABCD));
        assert_eq!(
            order.u32(&order.u32_bytes(0x0102_0304), 0),
            Some(0x0102_0304)
        );
    }
    assert_eq!(Endian::Big.u16_bytes(0x0102), [1, 2]);
    assert_eq!(Endian::Little.u32_bytes(0x0102_0304), [4, 3, 2, 1]);
}
