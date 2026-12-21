//! A composition visual with its own surface.

use super::Result;
use super::canvas::Canvas;
use super::device::Gfx;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
};
use windows::Win32::Graphics::DirectComposition::{
    IDCompositionEffectGroup, IDCompositionSurface, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM,
};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows_numerics::Matrix3x2;

/// A stable visual with a lazily allocated, content-sized surface. A parent
/// carries its children through a fade, translation or scale as one unit.
pub struct Panel {
    pub visual: IDCompositionVisual,
    effect: IDCompositionEffectGroup,
    surface: Option<IDCompositionSurface>,
    size: (f32, f32),
    scale: f32,
    opacity: f32,
    offset: (f32, f32),
}

impl Panel {
    pub fn new(gfx: &Gfx, parent: &IDCompositionVisual) -> Result<Panel> {
        // SAFETY: visual and parent share the same composition device.
        unsafe {
            let visual = gfx.dcomp.CreateVisual()?;
            let effect = gfx.dcomp.CreateEffectGroup()?;
            visual.SetEffect(&effect)?;
            // With a null reference, FALSE puts the new visual on top.
            parent.AddVisual(&visual, false, None::<&IDCompositionVisual>)?;
            Ok(Panel {
                visual,
                effect,
                surface: None,
                size: (0.0, 0.0),
                scale: 0.0,
                opacity: 1.0,
                offset: (0.0, 0.0),
            })
        }
    }

    pub fn set_opacity(&mut self, v: f32) -> Result<()> {
        let v = v.clamp(0.0, 1.0);
        if v != self.opacity {
            // SAFETY: plain property update on this visual's effect.
            unsafe { self.effect.SetOpacity2(v)? };
            self.opacity = v;
        }
        Ok(())
    }

    pub fn set_offset(&mut self, x: f32, y: f32) -> Result<()> {
        let offset = (x.round(), y.round());
        if self.offset != offset {
            // SAFETY: plain property updates in client pixels.
            unsafe {
                self.visual.SetOffsetX2(offset.0)?;
                self.visual.SetOffsetY2(offset.1)?;
            }
            self.offset = offset;
        }
        Ok(())
    }

    /// The caller tracks content changes. Size and density always invalidate pixels.
    pub fn paint(
        &mut self,
        gfx: &Gfx,
        size: (f32, f32),
        scale: f32,
        changed: bool,
        draw: impl FnOnce(&Canvas) -> Result<()>,
    ) -> Result<()> {
        if self.size != size || self.scale != scale || self.surface.is_none() {
            let px = |dip: f32| (dip * scale).ceil().max(1.0) as u32;
            // SAFETY: nonzero dimensions, premultiplied BGRA as required by DComp.
            unsafe {
                let surface = gfx.dcomp.CreateSurface(
                    px(size.0),
                    px(size.1),
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_ALPHA_MODE_PREMULTIPLIED,
                )?;
                self.visual.SetContent(&surface)?;
                self.surface = Some(surface);
            }
            self.size = size;
            self.scale = scale;
        } else if !changed {
            return Ok(());
        }
        let result = self.draw(gfx, draw);
        if result.is_err() {
            self.surface = None;
        }
        result
    }

    /// Scale and offset around the centre of a `w` x `h` pixel region (used by the glyph pop).
    pub fn set_scale_about_center(&self, k: f32, w_px: f32, h_px: f32) -> Result<()> {
        let m = Matrix3x2 {
            m11: k,
            m12: 0.0,
            m21: 0.0,
            m22: k,
            m31: w_px / 2.0 * (1.0 - k),
            m32: h_px / 2.0 * (1.0 - k),
        };
        // SAFETY: plain COM call.
        unsafe { self.visual.SetTransform2(&m) }
    }

    /// Rotates the visual clockwise around a point in surface pixels.
    pub fn set_rotation(&self, radians: f32, x: f32, y: f32) -> Result<()> {
        let (sin, cos) = radians.sin_cos();
        let m = Matrix3x2 {
            m11: cos,
            m12: sin,
            m21: -sin,
            m22: cos,
            m31: x * (1.0 - cos) + y * sin,
            m32: y * (1.0 - cos) - x * sin,
        };
        // SAFETY: plain COM call.
        unsafe { self.visual.SetTransform2(&m) }
    }

    /// Redraws the whole surface with `f`; the caller commits the composition afterwards.
    fn draw<F: FnOnce(&Canvas) -> Result<()>>(&self, gfx: &Gfx, f: F) -> Result<()> {
        // SAFETY: BeginDraw/EndDraw pairs are balanced even when `f` fails; the DXGI surface and the
        // bitmap wrapping it live until the target is reset.
        unsafe {
            let surface = self.surface.as_ref().expect("paint allocated a surface");
            let mut off = POINT::default();
            let dxs: IDXGISurface = surface.BeginDraw(None, &mut off)?;
            let dpi = 96.0 * self.scale;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: dpi,
                dpiY: dpi,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            let result = (|| -> Result<()> {
                let bmp = gfx.dc.CreateBitmapFromDxgiSurface(&dxs, Some(&props))?;
                gfx.dc.SetTarget(&bmp);
                gfx.dc.SetDpi(dpi, dpi);
                gfx.dc.BeginDraw();
                gfx.dc.SetTransform(&Matrix3x2::translation(
                    off.x as f32 / self.scale,
                    off.y as f32 / self.scale,
                ));
                gfx.dc.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));
                let canvas = Canvas {
                    dc: &gfx.dc,
                    brush: &gfx.brush,
                    gradients: &gfx.gradients,
                    icons: &gfx.icons,
                    fonts: &gfx.fonts,
                    scale: self.scale,
                };
                let drawn = f(&canvas);
                let ended = gfx.dc.EndDraw(None, None);
                gfx.dc.SetTarget(None);
                drawn.and(ended)
            })();
            let finished = surface.EndDraw();
            result.and(finished)
        }
    }
}
