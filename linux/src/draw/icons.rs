//! The Material Symbols Rounded icons (`shared/icons/material/`), generated at build time as path
//! tables in a 24 x 24 box and replayed on a Cairo context.

use gtk::cairo;

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

/// Side of the box the icon paths are drawn in.
pub const BOX: f64 = 24.0;

/// Adds the outline of `icon` to the current path of `cr`, scaled so its box is `size` wide with
/// the top-left corner at (`x`, `y`). The caller fills it (non-zero winding, the default).
pub fn append_path(cr: &cairo::Context, icon: Icon, x: f64, y: f64, size: f64) {
    let k = size / BOX;
    let pt = |px: f32, py: f32| (x + f64::from(px) * k, y + f64::from(py) * k);
    cr.new_path();
    let mut at = (0.0_f64, 0.0_f64);
    for op in icon.ops() {
        match *op {
            PathOp::MoveTo(px, py) => {
                at = pt(px, py);
                cr.move_to(at.0, at.1);
            }
            PathOp::LineTo(px, py) => {
                at = pt(px, py);
                cr.line_to(at.0, at.1);
            }
            PathOp::QuadTo(cx, cy, px, py) => {
                // Cairo has cubic curves only: raise the quadratic one.
                let (c, end) = (pt(cx, cy), pt(px, py));
                cr.curve_to(
                    at.0 + 2.0 / 3.0 * (c.0 - at.0),
                    at.1 + 2.0 / 3.0 * (c.1 - at.1),
                    end.0 + 2.0 / 3.0 * (c.0 - end.0),
                    end.1 + 2.0 / 3.0 * (c.1 - end.1),
                    end.0,
                    end.1,
                );
                at = end;
            }
            PathOp::CubicTo(x1, y1, x2, y2, px, py) => {
                let (a, b, end) = (pt(x1, y1), pt(x2, y2), pt(px, py));
                cr.curve_to(a.0, a.1, b.0, b.1, end.0, end.1);
                at = end;
            }
            PathOp::Close => cr.close_path(),
        }
    }
}

#[cfg(test)]
mod tests;
