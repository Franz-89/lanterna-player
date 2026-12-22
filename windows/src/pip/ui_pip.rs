//! The picture-in-picture switch of the compositor.

use crate::controls::bottom_bar::BarMode;
use crate::draw::Ui;
use crate::draw::gfx::Result;

impl Ui {
    pub fn set_pip(&mut self, on: bool) -> Result<()> {
        let mode = if on { BarMode::Pip } else { BarMode::Timeline };
        if self.bar.mode != mode {
            self.bar.set_mode(mode);
            self.layout();
        }
        Ok(())
    }
}
