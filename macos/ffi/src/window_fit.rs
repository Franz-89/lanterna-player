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

/// A picture size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct PictureSize {
    pub width: u32,
    pub height: u32,
}

/// The picture size the window is fitted to: the file's size turned by `rotation` degrees, or the
/// size the player reports (`displayed`) when it knows it; a 360 view keeps its panorama shape.
#[uniffi::export]
pub fn window_video_size(
    video: PictureSize,
    rotation: u32,
    displayed: Option<PictureSize>,
    is_360: bool,
) -> PictureSize {
    let (width, height) = core::window_video_size(
        (video.width, video.height),
        rotation,
        displayed.map(|d| (d.width, d.height)),
        is_360,
    );
    PictureSize { width, height }
}
