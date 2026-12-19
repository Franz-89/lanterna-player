use super::*;

/// `DRM_FORMAT_MOD_LINEAR`.
const MOD_LINEAR: u64 = 0;

#[test]
fn ioctl_number_matches_the_kernel_header() {
    // _IOW('b', 3, struct dma_buf_import_sync_file) from linux/dma-buf.h.
    assert_eq!(DMA_BUF_IOCTL_IMPORT_SYNC_FILE, 0x4008_6203);
    // _IOWR('b', 2, struct dma_buf_export_sync_file).
    assert_eq!(DMA_BUF_IOCTL_EXPORT_SYNC_FILE, 0xC008_6202);
    assert_eq!(FOURCC_XRGB8888, 0x3432_5258);
}

#[test]
fn extensions_match_whole_names() {
    let list = "EGL_EXT_image_dma_buf_import EGL_EXT_image_dma_buf_import_modifiers";
    assert!(has_extension(list, "EGL_EXT_image_dma_buf_import"));
    assert!(has_extension(
        list,
        "EGL_EXT_image_dma_buf_import_modifiers"
    ));
    assert!(!has_extension(list, "EGL_EXT_image_dma_buf"));
    assert!(!has_extension("", "EGL_EXT_image_dma_buf_import"));
}

#[test]
fn modifiers_are_those_gtk_takes_and_egl_can_render_to() {
    let other = u32::from_le_bytes(*b"AR24");
    let xr24 = FOURCC_XRGB8888;
    let gdk = [
        (xr24, 7),
        (xr24, MOD_LINEAR),
        (xr24, MOD_INVALID),
        (other, 9),
        (xr24, 5),
    ];
    // 5 is sample-only for EGL, 9 is another format, the implicit layout cannot be described.
    let egl = [(MOD_LINEAR, false), (5, true), (7, false), (9, false)];
    assert_eq!(choose_modifiers(&gdk, &egl), vec![MOD_LINEAR, 7]);
    // A driver that lists nothing: trust GTK's list.
    assert_eq!(choose_modifiers(&gdk, &[]), vec![MOD_LINEAR, 5, 7]);
    assert!(choose_modifiers(&[(other, MOD_LINEAR)], &egl).is_empty());
}

#[test]
fn a_missing_fence_descriptor_is_a_signalled_fence_only_without_an_egl_error() {
    assert_eq!(targets::fence_fd_outcome(7, EGL_SUCCESS), FenceFd::Fd(7));
    assert_eq!(
        targets::fence_fd_outcome(-1, EGL_SUCCESS),
        FenceFd::Signalled
    );
    // EGL_BAD_PARAMETER
    assert_eq!(targets::fence_fd_outcome(-1, 0x300C), FenceFd::Failed);
}
