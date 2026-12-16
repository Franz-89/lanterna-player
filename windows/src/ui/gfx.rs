//! Graphics device objects shared by all panels (Direct3D, Direct2D, DirectComposition,
//! DirectWrite), the [`Fonts`] set, the [`Canvas`] drawing helper and the [`Panel`] visual.

use windows::Win32::Foundation::{HMODULE, HWND, POINT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_BITMAP_BRUSH_PROPERTIES1, D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED, D2D1_COLOR_SPACE_SRGB, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateDevice,
    ID2D1Bitmap, ID2D1DeviceContext, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionEffectGroup, IDCompositionSurface, IDCompositionTarget,
    IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_LIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};
use windows::core::{Interface, PCWSTR};
use windows_numerics::{Matrix3x2, Vector2};

use crate::theme::{self, Color};
use crate::util::{Rect, utf16, wide};

pub type Result<T> = windows::core::Result<T>;

pub fn d2d_color(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a }
}

pub fn d2d_rect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h }
}

/// Alignment of single-line text inside its rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Text formats of the interface. Sizes are in dip: the device context scales them.
pub struct Fonts {
    pub dwrite: IDWriteFactory,
    pub body: IDWriteTextFormat,
    pub body_right: IDWriteTextFormat,
    pub small_center: IDWriteTextFormat,
    /// Small left-aligned text, one line.
    pub note: IDWriteTextFormat,
    /// Small left-aligned text that wraps, anchored at the top.
    pub note_wrap: IDWriteTextFormat,
    pub title: IDWriteTextFormat,
    pub osd: IDWriteTextFormat,
    pub button: IDWriteTextFormat,
    pub empty_name: IDWriteTextFormat,
    pub empty_hint: IDWriteTextFormat,
    pub icon_small: IDWriteTextFormat,
    pub icon_play: IDWriteTextFormat,
    pub icon_glyph: IDWriteTextFormat,
}

fn has_family(dwrite: &IDWriteFactory, name: &str) -> bool {
    // SAFETY: out-parameters point to live locals; the family name is NUL terminated and outlives the call.
    unsafe {
        let mut collection = None;
        if dwrite.GetSystemFontCollection(&mut collection, false).is_err() {
            return false;
        }
        let Some(collection) = collection else { return false };
        let (mut index, mut exists) = (0u32, false.into());
        let w = wide(name);
        collection.FindFamilyName(PCWSTR(w.as_ptr()), &mut index, &mut exists).is_ok() && exists.as_bool()
    }
}

fn pick_family(dwrite: &IDWriteFactory, candidates: &[&str]) -> String {
    candidates
        .iter()
        .find(|n| has_family(dwrite, n))
        .or(candidates.last())
        .map_or_else(|| "Segoe UI".to_string(), |s| (*s).to_string())
}

fn make_format(
    dwrite: &IDWriteFactory,
    family: &str,
    weight: DWRITE_FONT_WEIGHT,
    size: f32,
    align: Align,
    ellipsis: bool,
) -> Result<IDWriteTextFormat> {
    // SAFETY: arguments are valid; `w` outlives the call.
    unsafe {
        let w = wide(family);
        let f = dwrite.CreateTextFormat(
            PCWSTR(w.as_ptr()),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            windows::core::w!("it-it"),
        )?;
        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        f.SetTextAlignment(match align {
            Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        })?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        if ellipsis {
            let sign = dwrite.CreateEllipsisTrimmingSign(&f)?;
            let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
            f.SetTrimming(&trimming, &sign)?;
        }
        Ok(f)
    }
}

impl Fonts {
    pub fn new() -> Result<Fonts> {
        // SAFETY: creating the shared DirectWrite factory has no preconditions.
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let ui = pick_family(&dwrite, theme::UI_FONTS);
        let icons = pick_family(&dwrite, theme::ICON_FONTS);
        let n = DWRITE_FONT_WEIGHT_NORMAL;
        Ok(Fonts {
            body: make_format(&dwrite, &ui, n, theme::FONT_BODY, Align::Left, false)?,
            body_right: make_format(&dwrite, &ui, n, theme::FONT_BODY, Align::Right, false)?,
            small_center: make_format(&dwrite, &ui, n, theme::FONT_SMALL, Align::Center, false)?,
            note: make_format(&dwrite, &ui, n, theme::FONT_SMALL, Align::Left, true)?,
            note_wrap: {
                let f = make_format(&dwrite, &ui, n, theme::FONT_SMALL, Align::Left, false)?;
                // SAFETY: plain property setters on a format we own.
                unsafe {
                    f.SetParagraphAlignment(windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
                    f.SetWordWrapping(windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_WRAP)?;
                }
                f
            },
            title: make_format(&dwrite, &ui, DWRITE_FONT_WEIGHT_SEMI_BOLD, theme::FONT_TITLE, Align::Left, true)?,
            osd: make_format(&dwrite, &ui, n, theme::FONT_OSD, Align::Center, true)?,
            button: make_format(&dwrite, &ui, n, theme::FONT_BODY, Align::Center, false)?,
            empty_name: make_format(&dwrite, &ui, DWRITE_FONT_WEIGHT_LIGHT, theme::FONT_EMPTY_NAME, Align::Center, false)?,
            empty_hint: make_format(&dwrite, &ui, n, theme::FONT_BODY + 1.0, Align::Center, true)?,
            icon_small: make_format(&dwrite, &icons, n, theme::ICON_SIZE, Align::Center, false)?,
            icon_play: make_format(&dwrite, &icons, n, theme::PLAY_ICON_SIZE, Align::Center, false)?,
            icon_glyph: make_format(&dwrite, &icons, n, theme::GLYPH_ICON_SIZE, Align::Center, false)?,
            dwrite,
        })
    }

    /// Icon format for a size in dip (the three sizes used by the UI are cached).
    pub fn icon(&self, size: f32) -> &IDWriteTextFormat {
        if (size - theme::GLYPH_ICON_SIZE).abs() < 0.5 {
            &self.icon_glyph
        } else if (size - theme::PLAY_ICON_SIZE).abs() < 0.5 {
            &self.icon_play
        } else {
            &self.icon_small
        }
    }

    /// Width in dip of `text` laid out on one line with `format`.
    pub fn measure(&self, text: &str, format: &IDWriteTextFormat) -> f32 {
        let t = utf16(text);
        // SAFETY: the layout is created from a valid slice and used only inside this block.
        unsafe {
            let Ok(layout) = self.dwrite.CreateTextLayout(&t, format, 4096.0, 64.0) else { return 0.0 };
            let mut m = Default::default();
            if layout.GetMetrics(&mut m).is_ok() { m.widthIncludingTrailingWhitespace } else { 0.0 }
        }
    }
}

/// Device objects shared by every panel.
pub struct Gfx {
    _d3d: ID3D11Device,
    pub dc: ID2D1DeviceContext,
    pub dcomp: IDCompositionDevice,
    pub root: IDCompositionVisual,
    _target: IDCompositionTarget,
    brush: ID2D1SolidColorBrush,
    pub fonts: Fonts,
}

impl Gfx {
    pub fn new(hwnd: HWND) -> Result<Gfx> {
        // SAFETY: standard device creation; every out parameter points to a live local.
        unsafe {
            let mut dev: Option<ID3D11Device> = None;
            let create = |driver, dev: &mut Option<ID3D11Device>| {
                D3D11CreateDevice(
                    None,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(dev),
                    None,
                    None,
                )
            };
            if create(D3D_DRIVER_TYPE_HARDWARE, &mut dev).is_err() {
                log::warn!("hardware D3D11 device unavailable, using WARP");
                create(D3D_DRIVER_TYPE_WARP, &mut dev)?;
            }
            let d3d = dev.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            let dxgi: IDXGIDevice = d3d.cast()?;
            let d2d_dev = D2D1CreateDevice(&dxgi, None)?;
            let dc = d2d_dev.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
            let root = dcomp.CreateVisual()?;
            target.SetRoot(&root)?;
            let brush = dc.CreateSolidColorBrush(&d2d_color(theme::TEXT), None)?;
            let fonts = Fonts::new()?;
            Ok(Gfx { _d3d: d3d, dc, dcomp, root, _target: target, brush, fonts })
        }
    }

    pub fn commit(&self) -> Result<()> {
        // SAFETY: plain COM call.
        unsafe { self.dcomp.Commit() }
    }

    /// Creates a D2D bitmap from premultiplied BGRA pixels (`pitch` bytes per row).
    pub fn bitmap_from_bgra(&self, w: u32, h: u32, pixels: &[u8], pitch: u32) -> Result<ID2D1Bitmap> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        // SAFETY: `pixels` holds at least `pitch * h` bytes (checked by the caller) and is only read.
        unsafe {
            self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(pixels.as_ptr().cast()), pitch, &props)?.cast::<ID2D1Bitmap>()
        }
    }
}

/// Drawing helper over the device context while a panel is being drawn. Everything is in dip.
pub struct Canvas<'a> {
    pub dc: &'a ID2D1DeviceContext,
    brush: &'a ID2D1SolidColorBrush,
    pub fonts: &'a Fonts,
    pub scale: f32,
}

impl Canvas<'_> {
    /// One physical pixel in dip: the width of a crisp hairline.
    pub fn hairline(&self) -> f32 {
        1.0 / self.scale
    }

    fn solid(&self, c: Color) -> &ID2D1SolidColorBrush {
        // SAFETY: plain COM call on a live brush.
        unsafe { self.brush.SetColor(&d2d_color(c)) };
        self.brush
    }

    pub fn fill_rrect(&self, r: Rect, radius: f32, c: Color) {
        let rr = D2D1_ROUNDED_RECT { rect: d2d_rect(r), radiusX: radius, radiusY: radius };
        // SAFETY: as above.
        unsafe { self.dc.FillRoundedRectangle(&rr, self.solid(c)) };
    }

    /// Border drawn inside `r` (the stroke is centred on the inset rectangle).
    pub fn stroke_rrect(&self, r: Rect, radius: f32, width: f32, c: Color) {
        let inner = r.inflate(-width / 2.0, -width / 2.0);
        let rr = D2D1_ROUNDED_RECT {
            rect: d2d_rect(inner),
            radiusX: (radius - width / 2.0).max(0.0),
            radiusY: (radius - width / 2.0).max(0.0),
        };
        // SAFETY: as above.
        unsafe { self.dc.DrawRoundedRectangle(&rr, self.solid(c), width, None) };
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, radius: f32, c: Color) {
        let e = D2D1_ELLIPSE { point: Vector2 { x: cx, y: cy }, radiusX: radius, radiusY: radius };
        // SAFETY: as above.
        unsafe { self.dc.FillEllipse(&e, self.solid(c)) };
    }

    pub fn push_clip(&self, r: Rect) {
        // SAFETY: balanced with `pop_clip` by the caller.
        unsafe { self.dc.PushAxisAlignedClip(&d2d_rect(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }

    pub fn pop_clip(&self) {
        // SAFETY: see `push_clip`.
        unsafe { self.dc.PopAxisAlignedClip() };
    }

    pub fn text(&self, s: &str, r: Rect, format: &IDWriteTextFormat, c: Color) {
        let t = utf16(s);
        // SAFETY: drawing between BeginDraw/EndDraw; `t` outlives the call.
        unsafe {
            self.dc.DrawText(&t, format, &d2d_rect(r), self.solid(c), D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    /// One icon-font glyph centred in `r`.
    pub fn icon(&self, glyph: char, r: Rect, size: f32, c: Color) {
        let mut buf = [0u8; 4];
        self.text(glyph.encode_utf8(&mut buf), r, self.fonts.icon(size), c);
    }

    /// Vertical linear gradient from `top` to `bottom` colour over `r`.
    pub fn fill_vertical_gradient(&self, r: Rect, top: Color, bottom: Color) -> Result<()> {
        // SAFETY: gradient objects are created and used within this call.
        unsafe {
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: d2d_color(top) },
                D2D1_GRADIENT_STOP { position: 1.0, color: d2d_color(bottom) },
            ];
            let coll = self.dc.CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
            )?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { x: 0.0, y: r.y },
                endPoint: Vector2 { x: 0.0, y: r.bottom() },
            };
            let brush = self.dc.CreateLinearGradientBrush(&props, None, &coll)?;
            self.dc.FillRectangle(&d2d_rect(r), &brush);
            Ok(())
        }
    }

    /// Radial glow centred at `(cx, cy)` fading from `inner` to transparent at `radius`.
    pub fn fill_glow(&self, cx: f32, cy: f32, radius: f32, inner: Color) -> Result<()> {
        // SAFETY: as above.
        unsafe {
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: d2d_color(inner) },
                D2D1_GRADIENT_STOP { position: 1.0, color: d2d_color(inner.with_alpha(0.0)) },
            ];
            let coll = self.dc.CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
            )?;
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: Vector2 { x: cx, y: cy },
                gradientOriginOffset: Vector2 { x: 0.0, y: 0.0 },
                radiusX: radius,
                radiusY: radius,
            };
            let brush = self.dc.CreateRadialGradientBrush(&props, None, &coll)?;
            let e = D2D1_ELLIPSE { point: Vector2 { x: cx, y: cy }, radiusX: radius, radiusY: radius };
            self.dc.FillEllipse(&e, &brush);
            Ok(())
        }
    }

    /// Draws `bmp` (pixel size `bw` x `bh`) stretched into `dest` with rounded corners.
    pub fn draw_bitmap_rounded(&self, bmp: &ID2D1Bitmap, bw: f32, bh: f32, dest: Rect, radius: f32) -> Result<()> {
        // SAFETY: as above; the bitmap brush is dropped at the end of the call.
        unsafe {
            let props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
            };
            let brush = self.dc.CreateBitmapBrush(bmp, Some(&props), None)?;
            brush.SetTransform(&Matrix3x2 {
                m11: dest.w / bw,
                m12: 0.0,
                m21: 0.0,
                m22: dest.h / bh,
                m31: dest.x,
                m32: dest.y,
            });
            let rr = D2D1_ROUNDED_RECT { rect: d2d_rect(dest), radiusX: radius, radiusY: radius };
            self.dc.FillRoundedRectangle(&rr, &brush);
            Ok(())
        }
    }

    /// Draws text with the given alignment using the stock formats.
    pub fn label(&self, s: &str, r: Rect, align: Align, c: Color) {
        let f = match align {
            Align::Left => &self.fonts.body,
            Align::Center => &self.fonts.button,
            Align::Right => &self.fonts.body_right,
        };
        self.text(s, r, f, c);
    }
}

/// One DirectComposition visual with its own surface. Redrawing a panel never touches the others.
pub struct Panel {
    pub visual: IDCompositionVisual,
    effect: IDCompositionEffectGroup,
    surface: IDCompositionSurface,
    /// Allocated surface size in physical pixels.
    pub size_px: (i32, i32),
    scale: f32,
}

impl Panel {
    /// Creates a panel whose surface holds `w_dip` x `h_dip` at `scale`, above the existing panels.
    pub fn new(gfx: &Gfx, w_dip: f32, h_dip: f32, scale: f32) -> Result<Panel> {
        let (w, h) = ((w_dip * scale).ceil() as i32, (h_dip * scale).ceil() as i32);
        // SAFETY: standard DirectComposition object creation.
        unsafe {
            let surface = gfx.dcomp.CreateSurface(w as u32, h as u32, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
            let visual = gfx.dcomp.CreateVisual()?;
            visual.SetContent(&surface)?;
            let effect = gfx.dcomp.CreateEffectGroup()?;
            effect.SetOpacity2(0.0)?;
            visual.SetEffect(&effect)?;
            gfx.root.AddVisual(&visual, true, None::<&IDCompositionVisual>)?;
            Ok(Panel { visual, effect, surface, size_px: (w, h), scale })
        }
    }

    /// Removes the panel from the visual tree (the surface is released when the panel is dropped).
    pub fn detach(&self, gfx: &Gfx) -> Result<()> {
        // SAFETY: plain COM call on a visual that was added by `new`.
        unsafe { gfx.root.RemoveVisual(&self.visual) }
    }

    /// Opacity 0..1 (takes effect on the next commit).
    pub fn set_opacity(&self, v: f32) -> Result<()> {
        // SAFETY: plain COM calls.
        unsafe {
            self.effect.SetOpacity2(v.clamp(0.0, 1.0))?;
            self.visual.SetEffect(&self.effect)
        }
    }

    /// Position of the panel in client pixels.
    pub fn set_offset(&self, x: f32, y: f32) -> Result<()> {
        // SAFETY: plain COM calls.
        unsafe {
            self.visual.SetOffsetX2(x.round())?;
            self.visual.SetOffsetY2(y.round())
        }
    }

    /// Visible part of the surface in pixels (the surface is allocated for the largest case).
    pub fn set_clip(&self, w_px: f32, h_px: f32) -> Result<()> {
        // SAFETY: plain COM call.
        unsafe { self.visual.SetClip2(&D2D_RECT_F { left: 0.0, top: 0.0, right: w_px, bottom: h_px }) }
    }

    /// Scale and offset around the centre of a `w` x `h` pixel region (used by the glyph pop).
    pub fn set_scale_about_center(&self, k: f32, w_px: f32, h_px: f32) -> Result<()> {
        let m = Matrix3x2 { m11: k, m12: 0.0, m21: 0.0, m22: k, m31: w_px / 2.0 * (1.0 - k), m32: h_px / 2.0 * (1.0 - k) };
        // SAFETY: plain COM call.
        unsafe { self.visual.SetTransform2(&m) }
    }

    /// Redraws the whole surface with `f`; the caller commits the composition afterwards.
    pub fn draw<F: FnOnce(&Canvas) -> Result<()>>(&self, gfx: &Gfx, f: F) -> Result<()> {
        // SAFETY: BeginDraw/EndDraw pairs are balanced even when `f` fails; the DXGI surface and the
        // bitmap wrapping it live until the target is reset.
        unsafe {
            let mut off = POINT::default();
            let dxs: IDXGISurface = self.surface.BeginDraw(None, &mut off)?;
            let dpi = 96.0 * self.scale;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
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
                gfx.dc.SetTransform(&Matrix3x2::translation(off.x as f32 / self.scale, off.y as f32 / self.scale));
                gfx.dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
                let canvas = Canvas { dc: &gfx.dc, brush: &gfx.brush, fonts: &gfx.fonts, scale: self.scale };
                let drawn = f(&canvas);
                let ended = gfx.dc.EndDraw(None, None);
                gfx.dc.SetTarget(None);
                drawn.and(ended)
            })();
            let finished = self.surface.EndDraw();
            result.and(finished)
        }
    }
}
