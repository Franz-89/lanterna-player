//! When a loaded file sizes the window and from which picture size, so the Mac app opens pictures,
//! videos, audio and 360 views as the other apps do.

use lanterna_core::common::window_fit as core;

use crate::settings::WindowSize;

/// Whether a newly loaded file resizes the window to its picture.
#[uniffi::export]
pub fn should_fit_window(
    entering_image: bool,
    was_image: bool,
    from_audio: bool,
    window_size: WindowSize,
    user_shaped: bool,
) -> bool {
    core::should_fit_window(
        entering_image,
        was_image,
        from_audio,
        window_size.into(),
        user_shaped,
    )
}
