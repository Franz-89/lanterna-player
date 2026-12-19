use super::*;

#[test]
fn device_loss_codes_are_recognised() {
    assert!(is_device_lost(windows::core::HRESULT(0x887A0005u32 as i32)));
    assert!(is_device_lost(windows::core::HRESULT(0x8899000Cu32 as i32)));
    assert!(!is_device_lost(windows::core::HRESULT(
        0x80004005u32 as i32
    )));
}

#[test]
fn driver_internal_error_counts_as_device_loss() {
    assert!(is_device_lost(windows::core::HRESULT(0x887A0020u32 as i32)));
}

#[test]
fn rebuild_retry_delay_doubles_and_is_capped() {
    assert_eq!(rebuild_retry_delay_ms(0), 500);
    assert_eq!(rebuild_retry_delay_ms(1), 1000);
    assert_eq!(rebuild_retry_delay_ms(4), 8000);
    assert_eq!(rebuild_retry_delay_ms(40), 8000);
}

#[test]
fn thumbnails_go_to_the_local_folder_unless_the_profile_is_isolated() {
    use std::path::Path;
    let data = Path::new("C:/Roaming/Lanterna");
    let local = Path::new("C:/Local");
    assert_eq!(
        thumbnails_dir(data, Some(local)),
        local.join("Lanterna").join("thumbnails")
    );
    assert_eq!(thumbnails_dir(data, None), data.join("thumbnails"));
}
