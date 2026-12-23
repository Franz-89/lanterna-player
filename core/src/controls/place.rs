//! How wide the bar is and where it sits in the window.

use super::{BarMode, Rect};
use crate::theme::*;

/// The room the window has for its bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarSpace {
    /// The content of the window (below a header that covers nothing).
    pub window_w: f32,
    pub window_h: f32,
    /// What a side panel leaves of the width; `window_w` when there is none or it covers the bar.
    pub free_w: f32,
}

impl BarSpace {
    pub fn whole(window_w: f32, window_h: f32) -> Self {
        Self {
            window_w,
            window_h,
            free_w: window_w,
        }
    }

    /// The room for a bar of `mode`, in device-independent pixels.
    pub fn bar_width(&self, mode: BarMode) -> f32 {
        let within = |w: f32, most: f32| (w - 2.0 * mode.margin()).clamp(0.0, most);
        match mode {
            BarMode::Compact => {
                let cover = (self.window_h - 2.0 * AUDIO_PAD).max(0.0);
                (self.window_w - 3.0 * AUDIO_PAD - cover).max(0.0)
            }
            BarMode::Pip => within(self.window_w, PIP_BAR_MAX_W),
            BarMode::Picture | BarMode::Model => within(self.free_w, BAR_MAX_W),
            // Beside a panel the bar keeps the controls that never leave, as far as the window holds them.
            BarMode::Timeline if self.free_w < self.window_w => within(self.free_w, BAR_MAX_W)
                .max(BAR_FULL_MIN_W.min(within(self.window_w, BAR_MAX_W))),
            BarMode::Timeline => within(self.free_w, BAR_MAX_W),
        }
    }

    /// The bar in the window. `self` is in the pixels of the app and `scale` of them make one of the bar's:
    /// the origin falls on a whole pixel. `width` is the bar's own ([`super::BarLayout::width`]).
    pub fn place(&self, width: f32, mode: BarMode, scale: f32) -> Rect {
        let w = width * scale;
        let x = match mode {
            BarMode::Compact => self.window_w - AUDIO_PAD * scale - w,
            BarMode::Pip => (self.window_w - w) / 2.0,
            BarMode::Timeline | BarMode::Picture | BarMode::Model => (self.free_w - w) / 2.0,
        };
        Rect::new(
            x.round().max(0.0),
            (self.window_h - (mode.margin() + mode.height()) * scale).round(),
            w,
            mode.height() * scale,
        )
    }
}

#[cfg(test)]
mod tests;
