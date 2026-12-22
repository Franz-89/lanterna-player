//! Image mode transitions (the window-sizing rule is `lanterna_core::common::window_fit`).

use crate::app::App;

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
