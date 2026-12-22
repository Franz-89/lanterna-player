//! Screenshots the app has to draw itself (`RenderHost::save_still`).

use lanterna_core as lc;

use crate::*;

/// A picture the app has to draw for a screenshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Still {
    /// The 360 view as it is on screen, at the size of the video layer.
    View,
    /// The whole frame at the size it is shown at without scaling.
    Frame { width: u32, height: u32 },
}

impl From<lc::Still> for Still {
    fn from(s: lc::Still) -> Self {
        match s {
            lc::Still::View => Still::View,
            lc::Still::Frame { width, height } => Still::Frame { width, height },
        }
    }
}

impl From<Still> for lc::Still {
    fn from(s: Still) -> Self {
        match s {
            Still::View => lc::Still::View,
            Still::Frame { width, height } => lc::Still::Frame { width, height },
        }
    }
}

#[uniffi::export]
impl Player {
    /// Draws `still` into framebuffer `fbo`, first row at the top: the current frame in SDR colours,
    /// without subtitles, and for a frame without the window's zoom, pan and crop. For a view this is the
    /// flat picture the app then projects. On the thread of the current OpenGL context.
    pub fn render_still(&self, still: Still, fbo: i32, width: i32, height: i32) -> Res<()> {
        Ok(self.inner.render_still(still.into(), fbo, width, height)?)
    }
}

/// A size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct TextureSize {
    pub width: u32,
    pub height: u32,
}

/// The size of a texture for a picture of `width` x `height` pixels: its own, shrunk in proportion when a
/// side is longer than `limit`.
#[uniffi::export]
pub fn texture_size(width: u32, height: u32, limit: u32) -> TextureSize {
    let (width, height) = lc::video360::offscreen::texture_size((width, height), limit);
    TextureSize { width, height }
}
