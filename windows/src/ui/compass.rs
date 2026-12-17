//! The 360 compass: a round glass widget showing where the view points. The dial turns opposite to
//! the heading so that the direction being looked at is always at the top; the wedge is the field
//! of view. The glass itself is drawn once by the scene; only this content is redrawn when the view
//! changes.

use super::gfx::{Canvas, Result};
use crate::strings::{self, Key};
use crate::theme::{self, Color};
use crate::util::Rect;

/// Where the view points, as the compass shows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompassView {
    /// Heading in degrees, right (+).
    pub yaw: f32,
    /// Horizontal field of view in degrees.
    pub fov: f32,
}

/// Point at `bearing` degrees clockwise from the top, `radius` from the centre `(c, c)`.
fn at(c: f32, bearing: f32, radius: f32) -> (f32, f32) {
    let a = bearing.to_radians();
    (c + a.sin() * radius, c - a.cos() * radius)
}

/// Cardinal letters at their bearings: north is the straight-ahead direction of the file.
const CARDINALS: [(f32, Key); 4] = [
    (0.0, Key::CompassNorth),
    (90.0, Key::CompassEast),
    (180.0, Key::CompassSouth),
    (270.0, Key::CompassWest),
];

pub fn draw(c: &Canvas, d: f32, view: CompassView, hot: bool) -> Result<()> {
    let mid = d / 2.0;
    let r = mid;
    if hot {
        c.fill_circle(mid, mid, r - 1.5, theme::HOVER_BG);
    }
    // field of view wedge, always pointing up
    let half = (view.fov / 2.0).clamp(10.0, 75.0);
    let wedge_r = r * 0.84;
    let mut points = vec![(mid, mid)];
    let steps = (half * 2.0 / 5.0).ceil().max(2.0) as i32;
    for i in 0..=steps {
        points.push(at(mid, -half + 2.0 * half * i as f32 / steps as f32, wedge_r));
    }
    c.fill_polygon(&points, theme::WARM.with_alpha(0.30))?;
    c.line((mid, mid), at(mid, -half, wedge_r), 1.2, theme::WARM.with_alpha(0.85));
    c.line((mid, mid), at(mid, half, wedge_r), 1.2, theme::WARM.with_alpha(0.85));
    // ticks every 30 degrees between the letters
    for i in 0..12 {
        if i % 3 != 0 {
            let b = i as f32 * 30.0 - view.yaw;
            c.line(at(mid, b, r * 0.80), at(mid, b, r * 0.92), 1.2, Color::white(0.42));
        }
    }
    // letters (they stay upright; only their places turn)
    for (bearing, letter) in CARDINALS {
        let (x, y) = at(mid, bearing - view.yaw, r * 0.66);
        let colour = if bearing == 0.0 { theme::WARM } else { theme::TEXT };
        c.text(strings::text(letter), Rect::new(x - 8.0, y - 8.0, 16.0, 16.0), &c.fonts.compass, colour);
    }
    c.fill_circle(mid, mid, 2.0, theme::TEXT);
    Ok(())
}
