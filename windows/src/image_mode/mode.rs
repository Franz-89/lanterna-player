//! Bar switching for the bar set of the open file (the window-sizing rule is `lanterna_core::common::window_fit`).

use crate::app::App;

impl App {
    /// Brings the bottom bar to the bar set of the profile of the open file (the picture bar, the compact bar or
    /// the full transport bar). A file whose profile does not allow Picture-in-Picture takes the window out of it.
    pub(crate) fn sync_bar_set(&mut self) {
        self.end_image_pan();
        if !self.profile.pip {
            self.leave_pip();
        }
        self.sync_layout();
        self.dirty_bar = true;
    }
}
