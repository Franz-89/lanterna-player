//! Image mode transitions and window-sizing rules.

use crate::app::App;
use lanterna_core::settings::WindowSize;

/// Whether a newly loaded non-audio file should resize the window.
///
/// Entering image mode (from empty state, video or audio) sizes the window from the picture using
/// the video fitting rules. Moving from one image to the next keeps the current window size so the
/// picture fits into it. Video loads keep the existing rules.
pub(crate) fn should_fit_window(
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

impl App {
    /// Enters or leaves image mode (the only place that reacts to `MediaKind::Image`).
    pub(crate) fn set_image_mode(&mut self, image: bool) {
        self.end_image_pan();
        if self.win.image == image {
            if image && let Some(ui) = self.ui.as_mut() {
                ui.set_image_mode(true);
            }
            return;
        }
        if image {
            self.leave_pip();
        }
        self.win.image = image;
        if let Some(ui) = self.ui.as_mut() {
            ui.set_image_mode(image);
        }
        self.dirty_bar = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entering_image_from_empty_video_or_audio_sizes_and_image_to_image_keeps_size() {
        // From empty or video with Original/Half/Double -> resizes.
        for mode in [WindowSize::Original, WindowSize::Half, WindowSize::Double] {
            assert!(should_fit_window(true, false, false, mode, false));
            assert!(should_fit_window(true, false, false, mode, true));
        }
        // From empty with Custom and not user-shaped -> resizes; user-shaped -> keeps window.
        assert!(should_fit_window(
            true,
            false,
            false,
            WindowSize::Custom,
            false
        ));
        assert!(!should_fit_window(
            true,
            false,
            false,
            WindowSize::Custom,
            true
        ));
        // From audio -> always resizes back to picture even in Custom user-shaped mode.
        assert!(should_fit_window(
            true,
            false,
            true,
            WindowSize::Custom,
            true
        ));

        // From image to next image -> always keeps the window size.
        for mode in [
            WindowSize::Original,
            WindowSize::Half,
            WindowSize::Double,
            WindowSize::Custom,
        ] {
            for user_shaped in [false, true] {
                assert!(
                    !should_fit_window(true, true, false, mode, user_shaped),
                    "image->image must keep window size ({mode:?}, user_shaped={user_shaped})"
                );
            }
        }

        // Leaving image to a video behaves like any video load.
        assert!(should_fit_window(
            false,
            true,
            false,
            WindowSize::Original,
            true
        ));
        assert!(!should_fit_window(
            false,
            true,
            false,
            WindowSize::Custom,
            true
        ));
    }
}
