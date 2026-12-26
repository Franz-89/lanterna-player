//! The drawing surface: shapes, text, shadows and gradients.

use super::Result;
use super::d2d_color;
use super::d2d_rect;
use super::device::Gradients;
use super::fonts::Align;
use super::fonts::Fonts;
use crate::draw::icons::{Icon, build_geometry};
use crate::theme::{self, Color};
use crate::util::{Rect, utf16};
use std::cell::RefCell;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL,
    D2D1_BITMAP_BRUSH_PROPERTIES1, D2D1_BUFFER_PRECISION_8BPC_UNORM,
    D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED, D2D1_COLOR_SPACE_SRGB,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    ID2D1Bitmap, ID2D1DeviceContext, ID2D1LinearGradientBrush, ID2D1PathGeometry,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{DWRITE_MEASURING_MODE_NATURAL, IDWriteTextFormat};
use windows_numerics::{Matrix3x2, Vector2};

/// Drawing helper over the device context while a panel is being drawn. Everything is in dip.
pub struct Canvas<'a> {
    pub dc: &'a ID2D1DeviceContext,
    pub(crate) brush: &'a ID2D1SolidColorBrush,
    pub(crate) gradients: &'a Gradients,
    pub(crate) icons: &'a RefCell<[Option<ID2D1PathGeometry>; Icon::COUNT]>,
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
        let rr = D2D1_ROUNDED_RECT {
            rect: d2d_rect(r),
            radiusX: radius,
            radiusY: radius,
        };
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
        unsafe {
            self.dc
                .DrawRoundedRectangle(&rr, self.solid(c), width, None)
        };
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, radius: f32, c: Color) {
        let e = D2D1_ELLIPSE {
            point: Vector2 { x: cx, y: cy },
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: as above.
        unsafe { self.dc.FillEllipse(&e, self.solid(c)) };
    }

    /// Circular arc from the top, sweeping clockwise by less than one turn.
    pub fn stroke_arc(
        &self,
        center: (f32, f32),
        radius: f32,
        sweep: f32,
        width: f32,
        c: Color,
    ) -> Result<()> {
        let (x, y) = center;
        let (sin, cos) = sweep.sin_cos();
        let arc = D2D1_ARC_SEGMENT {
            point: Vector2 {
                x: x + radius * sin,
                y: y - radius * cos,
            },
            size: windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_F {
                width: radius,
                height: radius,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: if sweep > std::f32::consts::PI {
                D2D1_ARC_SIZE_LARGE
            } else {
                D2D1_ARC_SIZE_SMALL
            },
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
        unsafe {
            self.dc.DrawLine(
                Vector2 { x: a.0, y: a.1 },
                Vector2 { x: b.0, y: b.1 },
                self.solid(c),
                width,
                None,
            )
        };
    }

    /// Open line through `points` (at least two).
    pub fn polyline(&self, points: &[(f32, f32)], width: f32, c: Color) -> Result<()> {
        let Some((first, rest)) = points.split_first().filter(|(_, rest)| !rest.is_empty()) else {
            return Ok(());
        };
        // SAFETY: the geometry and its sink are used and closed within this call.
        unsafe {
            let geometry = self.dc.GetFactory()?.CreatePathGeometry()?;
            let sink = geometry.Open()?;
            let start = Vector2 {
                x: first.0,
                y: first.1,
            };
            sink.BeginFigure(start, D2D1_FIGURE_BEGIN_HOLLOW);
            for p in rest {
                sink.AddLine(Vector2 { x: p.0, y: p.1 });
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            self.dc.DrawGeometry(&geometry, self.solid(c), width, None);
        }
        Ok(())
    }

    /// The severity icon in the square `r`: an amber triangle for a warning, a red disc for an error.
    /// The shapes differ so that the severity does not depend on colour alone.
    pub fn notice_icon(
        &self,
        severity: lanterna_core::controls::notice::Severity,
        r: Rect,
    ) -> Result<()> {
        use lanterna_core::controls::notice::Severity;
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
                self.fill_polygon(
                    &[(cx, top), (cx + half, top + h), (cx - half, top + h)],
                    fill,
                )?;
                exclaim(top + h * 0.34, h * 0.52, 0.60);
            }
        }
        Ok(())
    }

    /// Filled polygon through `points` (at least three).
    pub fn fill_polygon(&self, points: &[(f32, f32)], c: Color) -> Result<()> {
        let Some((first, rest)) = points.split_first().filter(|(_, rest)| rest.len() >= 2) else {
            return Ok(());
        };
        // SAFETY: the geometry and its sink are used and closed within this call.
        unsafe {
            let factory = self.dc.GetFactory()?;
            let geometry = factory.CreatePathGeometry()?;
            let sink = geometry.Open()?;
            sink.BeginFigure(
                Vector2 {
                    x: first.0,
                    y: first.1,
                },
                D2D1_FIGURE_BEGIN_FILLED,
            );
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
        unsafe {
            self.dc
                .PushAxisAlignedClip(&d2d_rect(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE)
        };
    }

    pub fn pop_clip(&self) {
        // SAFETY: see `push_clip`.
        unsafe { self.dc.PopAxisAlignedClip() };
    }

    pub fn text(&self, s: &str, r: Rect, format: &IDWriteTextFormat, c: Color) {
        let t = utf16(s);
        // SAFETY: drawing between BeginDraw/EndDraw; `t` outlives the call.
        unsafe {
            self.dc.DrawText(
                &t,
                format,
                &d2d_rect(r),
                self.solid(c),
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// Draws a cached vector `icon` centred in `r` at `size` x `size` dip.
    pub fn icon(&self, icon: Icon, r: Rect, size: f32, c: Color) -> Result<()> {
        self.icon_rotated(icon, r, size, c, 0.0)
    }

    /// Draws a cached vector `icon` centred in `r` at `size` x `size` dip, rotated clockwise by `angle_rad`.
    pub fn icon_rotated(
        &self,
        icon: Icon,
        r: Rect,
        size: f32,
        c: Color,
        angle_rad: f32,
    ) -> Result<()> {
        let mut icons = self.icons.borrow_mut();
        let slot = &mut icons[icon as usize];
        let geom = match slot {
            Some(g) => g,
            None => {
                // SAFETY: GetFactory returns the live factory of this device context.
                let factory = unsafe { self.dc.GetFactory()? };
                let g = build_geometry(&factory, icon)?;
                slot.insert(g)
            }
        };
        let k = size / 24.0;
        let (sin, cos) = angle_rad.sin_cos();
        let (cx, cy) = r.center();
        let m11 = k * cos;
        let m12 = k * sin;
        let m21 = -k * sin;
        let m22 = k * cos;
        let m31 = cx - 12.0 * (m11 + m21);
        let m32 = cy - 12.0 * (m12 + m22);
        let mut prev = Matrix3x2::default();
        // SAFETY: transform is saved and restored around FillGeometry inside BeginDraw/EndDraw.
        unsafe {
            self.dc.GetTransform(&mut prev);
            let next = Matrix3x2 {
                m11: m11 * prev.m11 + m12 * prev.m21,
                m12: m11 * prev.m12 + m12 * prev.m22,
                m21: m21 * prev.m11 + m22 * prev.m21,
                m22: m21 * prev.m12 + m22 * prev.m22,
                m31: m31 * prev.m11 + m32 * prev.m21 + prev.m31,
                m32: m31 * prev.m12 + m32 * prev.m22 + prev.m32,
            };
            self.dc.SetTransform(&next);
            self.dc.FillGeometry(&*geom, self.solid(c), None);
            self.dc.SetTransform(&prev);
        }
        Ok(())
    }

    fn gradient(&self, r: Rect, colors: [Color; 4]) -> Result<ID2D1LinearGradientBrush> {
        let start = Vector2 { x: r.x, y: r.y };
        let end = Vector2 {
            x: r.x,
            y: r.bottom(),
        };
        let mut gradients = self.gradients.borrow_mut();
        if let Some((_, brush)) = gradients.iter().find(|(palette, _)| *palette == colors) {
            // SAFETY: this canvas is used serially on the UI thread.
            unsafe {
                brush.SetStartPoint(start);
                brush.SetEndPoint(end);
            }
            return Ok(brush.clone());
        }
        let mut stops = [0.0, 0.24, 0.68, 1.0].map(|position| D2D1_GRADIENT_STOP {
            position,
            ..Default::default()
        });
        for (stop, color) in stops.iter_mut().zip(colors) {
            stop.color = d2d_color(color);
        }
        // SAFETY: Direct2D copies the stop data. Brushes belong to this device.
        unsafe {
            let coll = self.dc.CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
            )?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: start,
                endPoint: end,
            };
            let brush = self.dc.CreateLinearGradientBrush(&props, None, &coll)?;
            gradients.push((colors, brush.clone()));
            Ok(brush)
        }
    }

    pub fn wash(&self, r: Rect, radius: f32, colors: [Color; 4]) -> Result<()> {
        let brush = self.gradient(r, colors)?;
        let rr = D2D1_ROUNDED_RECT {
            rect: d2d_rect(r),
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: drawn within the panel's BeginDraw / EndDraw scope.
        unsafe { self.dc.FillRoundedRectangle(&rr, &brush) };
        Ok(())
    }

    pub fn rim(&self, r: Rect, radius: f32) -> Result<()> {
        let w = self.hairline().max(0.75);
        let brush = self.gradient(r, theme::RIM)?;
        let inner = r.inflate(-w / 2.0, -w / 2.0);
        let rad = (radius - w / 2.0).max(0.0);
        let rr = D2D1_ROUNDED_RECT {
            rect: d2d_rect(inner),
            radiusX: rad,
            radiusY: rad,
        };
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
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: d2d_color(inner),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: d2d_color(inner.with_alpha(0.0)),
                },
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
            let e = D2D1_ELLIPSE {
                point: Vector2 { x: cx, y: cy },
                radiusX: radius,
                radiusY: radius,
            };
            self.dc.FillEllipse(&e, &brush);
            Ok(())
        }
    }

    /// Draws `bmp` (pixel size `bw` x `bh`) stretched into `dest` with rounded corners.
    pub fn draw_bitmap_rounded(
        &self,
        bmp: &ID2D1Bitmap,
        bw: f32,
        bh: f32,
        dest: Rect,
        radius: f32,
    ) -> Result<()> {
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
            let rr = D2D1_ROUNDED_RECT {
                rect: d2d_rect(dest),
                radiusX: radius,
                radiusY: radius,
            };
            self.dc.FillRoundedRectangle(&rr, &brush);
            Ok(())
        }
    }

    /// Draws `bmp` (pixel size `bw` x `bh`) into `dest` with rounded corners, scaled to fill it and
    /// centred: what does not fit is cropped, the picture is never stretched.
    pub fn draw_bitmap_cover(
        &self,
        bmp: &ID2D1Bitmap,
        bw: f32,
        bh: f32,
        dest: Rect,
        radius: f32,
    ) -> Result<()> {
        let (scale, x, y) = cover_placement(bw, bh, dest);
        // SAFETY: as above; the bitmap brush is dropped at the end of the call.
        unsafe {
            let props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
            };
            let brush = self.dc.CreateBitmapBrush(bmp, Some(&props), None)?;
            brush.SetTransform(&Matrix3x2 {
                m11: scale,
                m12: 0.0,
                m21: 0.0,
                m22: scale,
                m31: x,
                m32: y,
            });
            let rr = D2D1_ROUNDED_RECT {
                rect: d2d_rect(dest),
                radiusX: radius,
                radiusY: radius,
            };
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

/// The scale and the top-left corner that make a `bw` x `bh` picture cover `frame` entirely, centred.
fn cover_placement(bw: f32, bh: f32, frame: Rect) -> (f32, f32, f32) {
    let scale = (frame.w / bw).max(frame.h / bh);
    (
        scale,
        frame.x + (frame.w - bw * scale) / 2.0,
        frame.y + (frame.h - bh * scale) / 2.0,
    )
}

#[cfg(test)]
mod tests;
