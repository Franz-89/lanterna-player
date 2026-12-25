//! The 360 orientation sphere: a round glass widget showing the three world axes as seen from the
//! viewer. The world frame is rotated by the current view (yaw, pitch, roll) and seen from outside along
//! the line of sight: X (right, red), Y (up, green) and Z (the front of the video, blue).
//! The glass itself is drawn once by the scene; only this content is redrawn when the view changes.

use crate::draw::gfx::{Canvas, Result};
use crate::platform::util::Rect;
use crate::strings::{self, Key};
use crate::theme::{self, Color};
use lanterna_core::ViewState;
use lanterna_core::video360::orient::{self, Ink, Shape};

/// The widget square in client pixels: the top right of a content area `content_w_px` wide.
pub fn rect_px(content_w_px: f32, scale: f32) -> Rect {
    let d = theme::ORIENT_SIZE * scale;
    Rect::new(
        (content_w_px - d - theme::ORIENT_MARGIN * scale).round(),
        (theme::ORIENT_MARGIN * scale).round(),
        d,
        d,
    )
}

/// True when the pixel lies on the widget square.
pub fn hit(rect: Rect, x_px: i32, y_px: i32) -> bool {
    rect.contains(x_px as f32, y_px as f32)
}

/// The colour of an ink: the core fixes the axis colours and white, the theme gives the other two.
fn ink(ink: Ink, alpha: f32) -> Color {
    match (ink.rgb(), ink) {
        (Some([r, g, b]), _) => Color::rgba(r, g, b, 1.0).with_alpha(alpha),
        (None, Ink::HoverBg) => theme::HOVER_BG,
        (None, _) => theme::TEXT,
    }
}

/// Paints the sphere content in a square of `d` pixels: the shapes are the core's plan.
pub fn draw(c: &Canvas, d: f32, view: ViewState, hot: bool) -> Result<()> {
    for shape in orient::plan(view.yaw, view.pitch, view.roll, d, hot) {
        match shape {
            Shape::Glow {
                c: (x, y),
                r,
                alpha,
            } => c.fill_glow(x, y, r, Color::white(alpha))?,
            Shape::Disc {
                c: (x, y),
                r,
                ink: i,
                alpha,
            } => c.fill_circle(x, y, r, ink(i, alpha)),
            Shape::Line {
                a,
                b,
                width,
                ink: i,
                alpha,
            } => c.line(a, b, width, ink(i, alpha)),
            Shape::Letter {
                c: (x, y),
                ink: i,
                alpha,
            } => c.text(
                strings::text(Key::CompassNorth),
                Rect::new(x - 7.0, y - 7.0, 14.0, 14.0),
                &c.fonts.compass,
                ink(i, alpha),
            ),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
