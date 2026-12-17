//! The 360 compass: a round glass widget showing where the view points. The dial turns opposite to
//! the heading so that the direction being looked at is always at the top; the wedge is the field
//! of view. Same picture as the Windows compass (`windows/src/ui/compass.rs`).

use gtk::gsk;
use gtk::prelude::*;

use super::layout::Rect;
use super::paint::{Align, Font, Painter, rgba};
use crate::strings;
use crate::theme::{self, Color};

/// Where the view points, as the compass shows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompassView {
    /// Heading in degrees, right (+).
    pub yaw: f32,
    /// Horizontal field of view in degrees.
    pub fov: f32,
}

const FONT: Font = Font {
    size: theme::FONT_COMPASS,
    weight: gtk::pango::Weight::Semibold,
};

/// Cardinal letters at their bearings: north is the straight-ahead direction of the file.
/// Bearing and letter of the four compass marks, in the interface language.
fn cardinals() -> [(f32, &'static str); 4] {
    [
        (0.0, strings::compass_north()),
        (90.0, strings::compass_east()),
        (180.0, strings::compass_south()),
        (270.0, strings::compass_west()),
    ]
}

/// Where the compass sits: the top right of the video area, below the header bar.
pub fn rect(content_w: f32, top: f32) -> Rect {
    let d = theme::COMPASS_SIZE;
    Rect::new(
        (content_w - d - theme::COMPASS_MARGIN).round(),
        (top + theme::COMPASS_MARGIN).round(),
        d,
        d,
    )
}

/// Point at `bearing` degrees clockwise from the top, `radius` from the centre `(cx, cy)`.
fn at(cx: f32, cy: f32, bearing: f32, radius: f32) -> (f32, f32) {
    let a = bearing.to_radians();
    (cx + a.sin() * radius, cy - a.cos() * radius)
}

fn line(p: &Painter, from: (f32, f32), to: (f32, f32), width: f32, c: Color) {
    let b = gsk::PathBuilder::new();
    b.move_to(from.0, from.1);
    b.line_to(to.0, to.1);
    p.snap
        .append_stroke(&b.to_path(), &gsk::Stroke::new(width), &rgba(c));
}

/// Draws the compass content in `r` (the glass is drawn by the caller).
pub fn draw(p: &Painter, r: Rect, view: CompassView, hot: bool) {
    let (cx, cy) = r.center();
    let radius = r.w / 2.0;
    if hot {
        p.fill_circle(cx, cy, radius - 1.5, theme::HOVER_BG);
    }
    // field of view wedge, always pointing up
    let half = (view.fov / 2.0).clamp(10.0, 75.0);
    let wedge_r = radius * 0.84;
    let b = gsk::PathBuilder::new();
    b.move_to(cx, cy);
    let steps = (half * 2.0 / 5.0).ceil().max(2.0) as i32;
    for i in 0..=steps {
        let bearing = -half + 2.0 * half * i as f32 / steps as f32;
        let (x, y) = at(cx, cy, bearing, wedge_r);
        b.line_to(x, y);
    }
    b.close();
    p.snap.append_fill(
        &b.to_path(),
        gsk::FillRule::Winding,
        &rgba(theme::WARM.with_alpha(0.30)),
    );
    let edge = theme::WARM.with_alpha(0.85);
    line(p, (cx, cy), at(cx, cy, -half, wedge_r), 1.2, edge);
    line(p, (cx, cy), at(cx, cy, half, wedge_r), 1.2, edge);
    // ticks every 30 degrees between the letters
    for i in 0..12 {
        if i % 3 != 0 {
            let bearing = i as f32 * 30.0 - view.yaw;
            line(
                p,
                at(cx, cy, bearing, radius * 0.80),
                at(cx, cy, bearing, radius * 0.92),
                1.2,
                Color::white(0.42),
            );
        }
    }
    // letters (they stay upright; only their places turn)
    for (bearing, letter) in cardinals() {
        let (x, y) = at(cx, cy, bearing - view.yaw, radius * 0.66);
        let colour = if bearing == 0.0 {
            theme::WARM
        } else {
            theme::TEXT
        };
        p.text(
            letter,
            Rect::new(x - 8.0, y - 8.0, 16.0, 16.0),
            Align::Center,
            FONT,
            colour,
        );
    }
    p.fill_circle(cx, cy, 2.0, theme::TEXT);
}
