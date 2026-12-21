//! Image-mode view state on the compositor: switching the bottom bar between Image and Full.

use crate::controls::bottom_bar::BarMode;
use crate::draw::Ui;

impl Ui {
    pub fn set_image_mode(&mut self, on: bool) {
        if self.audio.is_some() || self.bar.mode == BarMode::Pip {
            return;
        }
        let mode = if on { BarMode::Image } else { BarMode::Full };
        if self.bar.mode != mode {
            self.bar.set_mode(mode);
            self.layout();
        }
    }
}
