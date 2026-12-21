//! Vector icons generated from `shared/icons/material/` and Direct2D path-geometry builder.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
    D2D1_FILL_MODE_WINDING,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_QUADRATIC_BEZIER_SEGMENT, ID2D1Factory, ID2D1PathGeometry,
};
use windows_numerics::Vector2;

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

/// Builds a Direct2D path geometry for `icon` in its 24x24 design box.
pub fn build_geometry(
    factory: &ID2D1Factory,
    icon: Icon,
) -> windows::core::Result<ID2D1PathGeometry> {
    // SAFETY: factory and sink are created, filled and closed within this function.
    unsafe {
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.SetFillMode(D2D1_FILL_MODE_WINDING);
        let mut open = false;
        for op in icon.ops() {
            match *op {
                PathOp::MoveTo(x, y) => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    sink.BeginFigure(Vector2 { x, y }, D2D1_FIGURE_BEGIN_FILLED);
                    open = true;
                }
                PathOp::LineTo(x, y) => sink.AddLine(Vector2 { x, y }),
                PathOp::QuadTo(x1, y1, x2, y2) => {
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                        point1: Vector2 { x: x1, y: y1 },
                        point2: Vector2 { x: x2, y: y2 },
                    });
                }
                PathOp::CubicTo(x1, y1, x2, y2, x3, y3) => {
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: Vector2 { x: x1, y: y1 },
                        point2: Vector2 { x: x2, y: y2 },
                        point3: Vector2 { x: x3, y: y3 },
                    });
                }
                PathOp::Close => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close()?;
        Ok(geometry)
    }
}

#[cfg(test)]
#[path = "../../../../shared/build/icons.rs"]
#[allow(dead_code)]
mod generator;

#[cfg(test)]
mod tests;
