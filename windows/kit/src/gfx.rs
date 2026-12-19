//! Graphics device objects shared by all panels (Direct3D, Direct2D, DirectComposition,
//! DirectWrite), the [`Fonts`] set, the [`Canvas`] drawing helper and the [`Panel`] visual.

use std::cell::RefCell;

use windows::Win32::Foundation::{HMODULE, HWND, POINT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_BITMAP_BRUSH_PROPERTIES1, D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED, D2D1_COLOR_SPACE_SRGB, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateDevice,
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    ID2D1Bitmap, ID2D1DeviceContext, ID2D1LinearGradientBrush, ID2D1SolidColorBrush,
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
use windows_core::{Interface, PCWSTR};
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
    /// Small left-aligned text, one line.
    pub note: IDWriteTextFormat,
    /// Small left-aligned text that wraps, anchored at the top.
    pub note_wrap: IDWriteTextFormat,
    pub title: IDWriteTextFormat,
    pub osd: IDWriteTextFormat,
    pub button: IDWriteTextFormat,
    /// Cardinal letters of the 360 compass.
    pub compass: IDWriteTextFormat,
    pub empty_name: IDWriteTextFormat,
    pub empty_hint: IDWriteTextFormat,
    pub chevron: IDWriteTextFormat,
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
    locale: PCWSTR,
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
            locale,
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
        Self::for_language(crate::strings::language())
    }

    pub fn for_language(lang: crate::strings::Lang) -> Result<Fonts> {
        // SAFETY: creating the shared DirectWrite factory has no preconditions.
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let ui = pick_family(&dwrite, theme::UI_FONTS);
        let icons = pick_family(&dwrite, theme::ICON_FONTS);
        let locale = wide(lang.code());
        let format = |family: &str, weight, size, align, ellipsis| {
            make_format(&dwrite, family, PCWSTR(locale.as_ptr()), weight, size, align, ellipsis)
        };
        let n = DWRITE_FONT_WEIGHT_NORMAL;
        Ok(Fonts {
            body: format(&ui, n, theme::FONT_BODY, Align::Left, false)?,
            body_right: format(&ui, n, theme::FONT_BODY, Align::Right, false)?,
            note: format(&ui, n, theme::FONT_SMALL, Align::Left, true)?,
            note_wrap: {
                let f = format(&ui, n, theme::FONT_SMALL, Align::Left, false)?;
                // SAFETY: plain property setters on a format we own.
                unsafe {
                    f.SetParagraphAlignment(windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
                    f.SetWordWrapping(windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_WRAP)?;
                }
                f
            },
            title: format(&ui, DWRITE_FONT_WEIGHT_SEMI_BOLD, theme::FONT_TITLE, Align::Left, true)?,
            osd: format(&ui, DWRITE_FONT_WEIGHT_SEMI_BOLD, theme::FONT_OSD, Align::Center, true)?,
            button: format(&ui, DWRITE_FONT_WEIGHT_SEMI_BOLD, theme::FONT_BODY, Align::Center, true)?,
            compass: format(&ui, DWRITE_FONT_WEIGHT_SEMI_BOLD, theme::FONT_COMPASS, Align::Center, false)?,
            empty_name: format(&ui, DWRITE_FONT_WEIGHT_LIGHT, theme::FONT_EMPTY_NAME, Align::Center, false)?,
            empty_hint: format(&ui, n, theme::FONT_BODY + 1.0, Align::Center, true)?,
            chevron: format(&icons, n, theme::CHEVRON_SIZE, Align::Center, false)?,
            icon_small: format(&icons, n, theme::ICON_SIZE, Align::Center, false)?,
            icon_play: format(&icons, n, theme::PLAY_ICON_SIZE, Align::Center, false)?,
            icon_glyph: format(&icons, n, theme::GLYPH_ICON_SIZE, Align::Center, false)?,
            dwrite,
        })
    }

    /// Cached icon formats in dip.
    pub fn icon(&self, size: f32) -> &IDWriteTextFormat {
        if (size - theme::CHEVRON_SIZE).abs() < 0.5 {
            &self.chevron
        } else if (size - theme::GLYPH_ICON_SIZE).abs() < 0.5 {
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

    /// A wrapped, top-aligned format for text whose measured height drives layout.
    pub fn wrapped(&self, size: f32, align: Align, lang: crate::strings::Lang) -> Result<IDWriteTextFormat> {
        let family = pick_family(&self.dwrite, theme::UI_FONTS);
        let locale = wide(lang.code());
        let format = make_format(&self.dwrite, &family, PCWSTR(locale.as_ptr()),
            DWRITE_FONT_WEIGHT_NORMAL, size, align, false)?;
        // A long path can contain a segment with no natural breaking points.
        unsafe {
            use windows::Win32::Graphics::DirectWrite::{DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_WORD_WRAPPING_EMERGENCY_BREAK};
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
        }
        Ok(format)
    }

    pub fn wrapped_height(&self, text: &str, format: &IDWriteTextFormat, width: f32) -> Result<f32> {
        // DirectWrite measures the same text and format that Canvas will draw.
        unsafe {
            let layout = self.dwrite.CreateTextLayout(&utf16(text), format, width, f32::MAX)?;
            let mut metrics = Default::default();
            layout.GetMetrics(&mut metrics)?;
            Ok(metrics.height.ceil() + 1.0)
        }
    }
}

// Only fixed theme palettes are cached. Moving the endpoints reuses a brush
// across all control sizes and monitor scales, including during scrubbing.
type Gradients = RefCell<Vec<([Color; 4], ID2D1LinearGradientBrush)>>;

/// Device objects shared by every panel.
pub struct Gfx {
    _d3d: ID3D11Device,
    pub dc: ID2D1DeviceContext,
    pub dcomp: IDCompositionDevice,
    pub root: IDCompositionVisual,
    _target: IDCompositionTarget,
    brush: ID2D1SolidColorBrush,
    gradients: Gradients,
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
                log::warn!(target: "lanterna::ui::gfx", "hardware D3D11 device unavailable, using WARP");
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
            Ok(Gfx { _d3d: d3d, dc, dcomp, root, _target: target, brush, gradients: Gradients::default(), fonts })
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
    gradients: &'a Gradients,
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

    /// Circular arc from the top, sweeping clockwise by less than one turn.
    pub fn stroke_arc(&self, center: (f32, f32), radius: f32, sweep: f32, width: f32, c: Color) -> Result<()> {
        let (x, y) = center;
        let (sin, cos) = sweep.sin_cos();
        let arc = D2D1_ARC_SEGMENT {
            point: Vector2 { x: x + radius * sin, y: y - radius * cos },
            size: windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_F { width: radius, height: radius },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: if sweep > std::f32::consts::PI { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
        };
        // SAFETY: the geometry and its sink are used and closed within this call.
        unsafe {
            let geometry = self.dc.GetFactory()?.CreatePathGeometry()?;
            let sink = geometry.Open()?;
            sink.BeginFigure(Vector2 { x, y: y - radius }, D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&arc);
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            self.dc.DrawGeometry(&geometry, self.solid(c), width, None);
        }
        Ok(())
    }

    /// Straight line from `a` to `b`.
    pub fn line(&self, a: (f32, f32), b: (f32, f32), width: f32, c: Color) {
        // SAFETY: as above.
        unsafe { self.dc.DrawLine(Vector2 { x: a.0, y: a.1 }, Vector2 { x: b.0, y: b.1 }, self.solid(c), width, None) };
    }

    /// The severity icon in the square `r`: an amber triangle for a warning, a red disc for an error.
    /// The shapes differ so that the severity does not depend on colour alone.
    pub fn notice_icon(&self, severity: crate::notice::Severity, r: Rect) -> Result<()> {
        use crate::notice::Severity;
        let (cx, d) = (r.x + r.w / 2.0, r.w.min(r.h));
        let cy = r.y + r.h / 2.0;
        let (fill, mark) = match severity {
            Severity::Info => return Ok(()),
            Severity::Warning => (theme::NOTICE_WARNING, theme::NOTICE_WARNING_MARK),
            Severity::Error => (theme::NOTICE_ERROR, theme::NOTICE_ERROR_MARK),
        };
        // The mark: a stem from `y0` and a dot below it, together `span` tall.
        let exclaim = |y0: f32, span: f32, stem: f32| {
            let w = (d * 0.15).max(1.4);
            self.line((cx, y0), (cx, y0 + span * stem), w, mark);
            self.fill_circle(cx, y0 + span * 0.88, w * 0.62, mark);
        };
        match severity {
            Severity::Error => {
                self.fill_circle(cx, cy, d / 2.0, fill);
                exclaim(cy - d * 0.27, d * 0.54, 0.60);
            }
            _ => {
                let (h, half) = (d * 0.92, d / 2.0);
                let top = cy - h / 2.0;
                self.fill_polygon(&[(cx, top), (cx + half, top + h), (cx - half, top + h)], fill)?;
                exclaim(top + h * 0.34, h * 0.52, 0.60);
            }
        }
        Ok(())
    }

    /// Filled polygon through `points` (at least three).
    pub fn fill_polygon(&self, points: &[(f32, f32)], c: Color) -> Result<()> {
        let Some((first, rest)) = points.split_first().filter(|(_, rest)| rest.len() >= 2) else { return Ok(()) };
        // SAFETY: the geometry and its sink are used and closed within this call.
        unsafe {
            let factory = self.dc.GetFactory()?;
            let geometry = factory.CreatePathGeometry()?;
            let sink = geometry.Open()?;
            sink.BeginFigure(Vector2 { x: first.0, y: first.1 }, D2D1_FIGURE_BEGIN_FILLED);
            for p in rest {
                sink.AddLine(Vector2 { x: p.0, y: p.1 });
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            self.dc.FillGeometry(&geometry, self.solid(c), None);
        }
        Ok(())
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

    fn gradient(&self, r: Rect, colors: [Color; 4]) -> Result<ID2D1LinearGradientBrush> {
        let start = Vector2 { x: r.x, y: r.y };
        let end = Vector2 { x: r.x, y: r.bottom() };
        let mut gradients = self.gradients.borrow_mut();
        if let Some((_, brush)) = gradients.iter().find(|(palette, _)| *palette == colors) {
            // SAFETY: this canvas is used serially on the UI thread.
            unsafe {
                brush.SetStartPoint(start);
                brush.SetEndPoint(end);
            }
            return Ok(brush.clone());
        }
        let mut stops = [0.0, 0.24, 0.68, 1.0].map(|position| D2D1_GRADIENT_STOP { position, ..Default::default() });
        for (stop, color) in stops.iter_mut().zip(colors) {
            stop.color = d2d_color(color);
        }
        // SAFETY: Direct2D copies the stop data. Brushes belong to this device.
        unsafe {
            let coll = self.dc.CreateGradientStopCollection(
                &stops, D2D1_COLOR_SPACE_SRGB, D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
            )?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: start, endPoint: end };
            let brush = self.dc.CreateLinearGradientBrush(&props, None, &coll)?;
            gradients.push((colors, brush.clone()));
            Ok(brush)
        }
    }

    pub fn wash(&self, r: Rect, radius: f32, colors: [Color; 4]) -> Result<()> {
        let brush = self.gradient(r, colors)?;
        let rr = D2D1_ROUNDED_RECT { rect: d2d_rect(r), radiusX: radius, radiusY: radius };
        // SAFETY: drawn within the panel's BeginDraw / EndDraw scope.
        unsafe { self.dc.FillRoundedRectangle(&rr, &brush) };
        Ok(())
    }

    pub fn rim(&self, r: Rect, radius: f32) -> Result<()> {
        let w = self.hairline().max(0.75);
        let brush = self.gradient(r, theme::RIM)?;
        let inner = r.inflate(-w / 2.0, -w / 2.0);
        let rad = (radius - w / 2.0).max(0.0);
        let rr = D2D1_ROUNDED_RECT { rect: d2d_rect(inner), radiusX: rad, radiusY: rad };
        // SAFETY: as above.
        unsafe { self.dc.DrawRoundedRectangle(&rr, &brush, w, None) };
        Ok(())
    }

    /// Retained backing only. Nested, offset silhouettes approximate the falloff
    /// of an ambient and a contact shadow without sampling the video or a blur pass.
    pub fn glass(&self, r: Rect, radius: f32, tint: Color) -> Result<()> {
        let spread = theme::SHADOW_PAD - theme::SHADOW_DROP;
        for i in (0..12).rev() {
            let t = (i as f32 + 0.5) / 12.0;
            let d = t * spread;
            let mut shadow = r.inflate(d, d);
            shadow.y += theme::SHADOW_DROP;
            self.fill_rrect(shadow, radius + d, Color::black(0.058 * (1.0 - t).powi(2)));
        }
        self.fill_rrect(r, radius, tint);
        self.wash(r, radius, theme::GLASS_LIGHT)?;
        self.stroke_rrect(r.inflate(-1.0, -1.0), radius - 1.0, 1.0, Color::black(0.15));
        self.rim(r, radius)
    }

    pub fn focus(&self, r: Rect, radius: f32) {
        self.stroke_rrect(r.inflate(3.0, 3.0), radius + 3.0, 3.0, Color::black(0.65));
        self.stroke_rrect(r.inflate(3.0, 3.0), radius + 3.0, 2.0, theme::FOCUS_RING);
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
                visual, effect, surface: None, size: (0.0, 0.0), scale: 0.0,
                opacity: 1.0, offset: (0.0, 0.0),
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
    pub fn paint(&mut self, gfx: &Gfx, size: (f32, f32), scale: f32, changed: bool,
                 draw: impl FnOnce(&Canvas) -> Result<()>) -> Result<()> {
        if self.size != size || self.scale != scale || self.surface.is_none() {
            let px = |dip: f32| (dip * scale).ceil().max(1.0) as u32;
            // SAFETY: nonzero dimensions, premultiplied BGRA as required by DComp.
            unsafe {
                let surface = gfx.dcomp.CreateSurface(px(size.0), px(size.1), DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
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
        let m = Matrix3x2 { m11: k, m12: 0.0, m21: 0.0, m22: k, m31: w_px / 2.0 * (1.0 - k), m32: h_px / 2.0 * (1.0 - k) };
        // SAFETY: plain COM call.
        unsafe { self.visual.SetTransform2(&m) }
    }

    /// Rotates the visual clockwise around a point in surface pixels.
    pub fn set_rotation(&self, radians: f32, x: f32, y: f32) -> Result<()> {
        let (sin, cos) = radians.sin_cos();
        let m = Matrix3x2 {
            m11: cos, m12: sin, m21: -sin, m22: cos,
            m31: x * (1.0 - cos) + y * sin, m32: y * (1.0 - cos) - x * sin,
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
                let canvas = Canvas { dc: &gfx.dc, brush: &gfx.brush, gradients: &gfx.gradients, fonts: &gfx.fonts, scale: self.scale };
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
