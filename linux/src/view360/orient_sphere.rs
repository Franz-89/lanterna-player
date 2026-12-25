//! The 360 orientation sphere: a round glass widget showing the three world axes as seen from the
//! viewer. The world frame is rotated by the current view (yaw, pitch, roll) and seen from outside along
//! the line of sight: X (right, red), Y (up, green) and Z (the front of the video, blue).
//! Same picture as the Windows one (`windows/src/view360/orient_sphere.rs`).

use gtk::prelude::*;
use gtk::{graphene, gsk};

use crate::controls::layout::Rect;
use crate::draw::paint::{Align, Font, Painter, graphene_rect, line, rgba};
use crate::i18n;
use crate::theme::{self, Color};
use lanterna_core::ViewState;
use lanterna_core::video360::orient::{self, Ink, Shape};

const FONT: Font = Font {
    size: theme::FONT_COMPASS,
    weight: gtk::pango::Weight::Semibold,
};

/// Where the sphere sits: the top right of the video area, below the header bar.
pub fn rect(content_w: f32, top: f32) -> Rect {
    let d = theme::ORIENT_SIZE;
    Rect::new(
        (content_w - d - theme::ORIENT_MARGIN).round(),
        (top + theme::ORIENT_MARGIN).round(),
        d,
        d,
    )
}

/// A radial glow around `(cx, cy)`, `inner` at the centre fading to transparent at `radius`, kept
/// inside `clip` (the widget square, which is the surface Windows paints it on).
fn glow(p: &Painter, clip: Rect, (cx, cy): (f32, f32), radius: f32, inner: Color) {
    p.snap.append_radial_gradient(
        &graphene_rect(clip),
        &graphene::Point::new(cx, cy),
        radius,
        radius,
        0.0,
        1.0,
        &[
            gsk::ColorStop::new(0.0, rgba(inner)),
            gsk::ColorStop::new(1.0, rgba(inner.with_alpha(0.0))),
        ],
    );
}

/// The colour of an ink: the core fixes the axis colours and white, the theme gives the other two.
fn ink(ink: Ink, alpha: f32) -> Color {
    match (ink.rgb(), ink) {
        (Some([r, g, b]), _) => Color::rgba(r, g, b, 1.0).with_alpha(alpha),
        (None, Ink::HoverBg) => theme::HOVER_BG,
        (None, _) => theme::TEXT,
    }
}

/// Paints the sphere content in `r` (the glass is drawn by the caller): the shapes are the core's plan,
/// in the pixels of the square.
pub fn draw(p: &Painter, r: Rect, view: ViewState, hot: bool) {
    let at = |(x, y): (f32, f32)| (r.x + x, r.y + y);
    for shape in orient::plan(view.yaw, view.pitch, view.roll, r.w, hot) {
        match shape {
            Shape::Glow {
                c,
                r: radius,
                alpha,
            } => glow(p, r, at(c), radius, Color::white(alpha)),
            Shape::Disc {
                c,
                r: radius,
                ink: i,
                alpha,
            } => {
                let (x, y) = at(c);
                p.fill_circle(x, y, radius, ink(i, alpha));
            }
            Shape::Line {
                a,
                b,
                width,
                ink: i,
                alpha,
            } => line(p, at(a), at(b), width, ink(i, alpha)),
            Shape::Letter { c, ink: i, alpha } => {
                let (x, y) = at(c);
                p.text(
                    i18n::compass_north(),
                    Rect::new(x - 7.0, y - 7.0, 14.0, 14.0),
                    Align::Center,
                    FONT,
                    ink(i, alpha),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests;
