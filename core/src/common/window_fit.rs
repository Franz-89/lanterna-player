//! When a newly loaded file sizes the window (every app asks here), and from which picture size
//! (Linux, which reads the size mpv reports; Windows and macOS size from core's merged video size).

use crate::settings::WindowSize;

/// Whether a newly loaded file resizes the window to its picture.
///
/// - One picture after another keeps the window: the new picture takes its place.
/// - Coming from audio always sizes it: the window was the compact audio one.
/// - Otherwise the "Window size" setting decides: Half, Original and Double size it every time;
///   Custom sizes it until the user has given the window a shape of their own.
pub fn should_fit_window(
    entering_image: bool,
    was_image: bool,
    from_audio: bool,
    window_size: WindowSize,
    user_shaped: bool,
) -> bool {
    if entering_image && was_image {
        return false;
    }
    from_audio || !(window_size == WindowSize::Custom && user_shaped)
}

/// The picture size the window is fitted to, in pixels.
///
/// `video` is the size of the file (for a 360 file of several tracks, the merged picture the
/// player shows as a sphere), `rotation` the turn it is shown with in degrees clockwise and
/// `displayed` the size the player reports once it has decoded (pixel aspect ratio and rotation
/// applied), when it does. A 360 view is shaped like its flat panorama (2:1 for equirectangular),
/// not like the strip of tracks or the lens pair the player plays, so the player's own size is
/// ignored there.
pub fn window_video_size(
    video: (u32, u32),
    rotation: u32,
    displayed: Option<(u32, u32)>,
    is_360: bool,
) -> (u32, u32) {
    let turned = if matches!(rotation % 360, 90 | 270) {
        (video.1, video.0)
    } else {
        video
    };
    if is_360 {
        turned
    } else {
        displayed.unwrap_or(turned)
    }
}

#[cfg(test)]
mod tests;
