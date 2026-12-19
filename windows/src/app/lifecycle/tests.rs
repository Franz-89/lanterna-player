use super::*;

#[test]
fn device_loss_codes_are_recognised() {
    assert!(is_device_lost(windows::core::HRESULT(0x887A0005u32 as i32)));
    assert!(is_device_lost(windows::core::HRESULT(0x8899000Cu32 as i32)));
    assert!(!is_device_lost(windows::core::HRESULT(
        0x80004005u32 as i32
    )));
}
