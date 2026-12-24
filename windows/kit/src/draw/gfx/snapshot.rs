//! Drawing into memory, for the tests that write what a panel looks like to a picture.

use super::Result;
use super::canvas::Canvas;
use super::d2d_color;
use super::device::Gfx;
use crate::theme::Color;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_MAP_OPTIONS_READ,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

/// What was drawn: rows of `width` RGBA pixels, opaque.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Gfx {
    /// Draws `draw` over `background` on a surface of `size` dips at `scale`, and reads it back.
    pub fn snapshot(
        &self,
        size: (f32, f32),
        scale: f32,
        background: Color,
        draw: impl FnOnce(&Canvas) -> Result<()>,
    ) -> Result<Picture> {
        let px = |dip: f32| (dip * scale).ceil().max(1.0) as u32;
        let pixels = D2D_SIZE_U {
            width: px(size.0),
            height: px(size.1),
        };
        let dpi = 96.0 * scale;
        let props = |options| D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi,
            dpiY: dpi,
            bitmapOptions: options,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        // SAFETY: both bitmaps live to the end of the block; the mapped memory is read within its
        // `pitch * height` bytes before it is unmapped.
        unsafe {
            let target =
                self.dc
                    .CreateBitmap(pixels, None, 0, &props(D2D1_BITMAP_OPTIONS_TARGET))?;
            let read = self.dc.CreateBitmap(
                pixels,
                None,
                0,
                &props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW),
            )?;
            self.dc.SetTarget(&target);
            self.dc.SetDpi(dpi, dpi);
            self.dc.BeginDraw();
            self.dc.Clear(Some(&d2d_color(background)));
            let drawn = draw(&Canvas {
                dc: &self.dc,
                brush: &self.brush,
                gradients: &self.gradients,
                icons: &self.icons,
                fonts: &self.fonts,
                scale,
            });
            let ended = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None);
            drawn.and(ended)?;
            read.CopyFromBitmap(None, &target, None)?;
            let map = read.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut rgba = Vec::with_capacity(pixels.width as usize * pixels.height as usize * 4);
            for y in 0..pixels.height {
                let row = std::slice::from_raw_parts(
                    map.bits.add((y * map.pitch) as usize),
                    pixels.width as usize * 4,
                );
                for p in row.as_chunks::<4>().0 {
                    rgba.extend([p[2], p[1], p[0], 255]);
                }
            }
            read.Unmap()?;
            Ok(Picture {
                width: pixels.width,
                height: pixels.height,
                rgba,
            })
        }
    }
}
