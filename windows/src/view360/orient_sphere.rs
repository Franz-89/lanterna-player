//! The 360 orientation sphere: a round glass widget showing the three world axes as seen from the
//! viewer. The world frame is rotated by the current view (yaw, pitch, roll), so the centre of the
//! disc is where the video looks: X (right, red), Y (up, green) and Z (the front of the video, blue).
//! The glass itself is drawn once by the scene; only this content is redrawn when the view changes.

use crate::draw::gfx::{Canvas, Result};
use crate::platform::util::Rect;
use crate::strings::{self, Key};
use crate::theme::{self, Color};
use lanterna_core::video360::orient as core_orient;

/// Where the view points, as the sphere shows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrientView {
    /// Heading in degrees, right (+).
    pub yaw: f32,
    /// Look up (+), degrees.
    pub pitch: f32,
    /// Horizon tilt, clockwise (+), degrees.
    pub roll: f32,
    /// Horizontal field of view in degrees.
    pub fov: f32,
}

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

/// A world vector as the viewer sees it: `x` to the right, `y` up (both on the screen, y up here)
/// and `z` along the line of sight: positive is ahead, in the half of the sphere being looked at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// Screen point of a seen vector for a sphere of `radius` around `(mid, mid)`.
fn at(mid: f32, radius: f32, s: Seen) -> (f32, f32) {
    (mid + s.x * radius, mid - s.y * radius)
}

const RED: Color = Color::rgba(1.0, 0.40, 0.40, 1.0);
const GREEN: Color = Color::rgba(0.42, 0.88, 0.48, 1.0);
const BLUE: Color = Color::rgba(0.42, 0.66, 1.0, 1.0);

/// One half of an axis: its seen end point and how to draw it.
struct Arm {
    end: Seen,
    colour: Color,
    positive: bool,
}

/// The seen end points of the six axis halves, the farthest first, from the core's orientation maths.
fn arms(view: &OrientView) -> Vec<Arm> {
    let (yaw, pitch, roll) = (
        f64::from(view.yaw),
        f64::from(view.pitch),
        f64::from(view.roll),
    );
    core_orient::arms(yaw, pitch, roll)
        .into_iter()
        .map(|a| Arm {
            end: seen(a.end),
            colour: match a.axis {
                core_orient::Axis::X => RED,
                core_orient::Axis::Y => GREEN,
                core_orient::Axis::Z => BLUE,
            },
            positive: a.positive,
        })
        .collect()
}

fn seen(s: core_orient::Seen) -> Seen {
    Seen {
        x: s.x as f32,
        y: s.y as f32,
        z: s.z as f32,
    }
}

/// Segments `(from, to)` of a closed curve of seen points.
fn segments(points: Vec<core_orient::Seen>) -> Vec<(Seen, Seen)> {
    points
        .windows(2)
        .map(|w| (seen(w[0]), seen(w[1])))
        .collect()
}

/// The curve of a ring as segments.
type Ring = Vec<(Seen, Seen)>;

fn rings(view: &OrientView) -> (Ring, Ring) {
    let (yaw, pitch, roll) = (
        f64::from(view.yaw),
        f64::from(view.pitch),
        f64::from(view.roll),
    );
    (
        segments(core_orient::horizon(yaw, pitch, roll)),
        segments(core_orient::meridian(yaw, pitch, roll)),
    )
}

pub fn draw(c: &Canvas, d: f32, view: OrientView, hot: bool) -> Result<()> {
    let mid = d / 2.0;
    if hot {
        c.fill_circle(mid, mid, mid - 1.5, theme::HOVER_BG);
    }
    // a soft light from the upper left, so the disc reads as a ball
    c.fill_glow(mid * 0.78, mid * 0.74, mid * 1.15, Color::white(0.10))?;

    let radius = mid * 0.70;
    let edge = Color::white(1.0);
    // silhouette of the sphere
    let rim = 72;
    for i in 0..rim {
        let a = i as f32 / rim as f32 * std::f32::consts::TAU;
        let b = (i + 1) as f32 / rim as f32 * std::f32::consts::TAU;
        c.line(
            (mid + a.cos() * radius, mid - a.sin() * radius),
            (mid + b.cos() * radius, mid - b.sin() * radius),
            1.0,
            edge.with_alpha(0.20),
        );
    }

    // great circles: the horizon (equator) and one meridian through the front and the top
    let (horizon, meridian) = rings(&view);
    let ring = |segs: &[(Seen, Seen)], front: bool, width: f32, alpha: f32| {
        for (i, (a, b)) in segs.iter().enumerate() {
            let ahead = (a.z + b.z) * 0.5 >= 0.0;
            if ahead != front {
                continue;
            }
            // the far half is dashed
            if !front && i % 2 == 1 {
                continue;
            }
            c.line(
                at(mid, radius, *a),
                at(mid, radius, *b),
                width,
                edge.with_alpha(alpha),
            );
        }
    };
    let arms = arms(&view);
    let mut z_tip = None;
    let mut arm = |a: &Arm| {
        // 0 far .. 1 near
        let near = (a.end.z * 0.5 + 0.5).clamp(0.0, 1.0);
        let alpha = 0.55 + 0.45 * near;
        if a.positive {
            let tip = at(mid, radius, a.end);
            c.line((mid, mid), tip, 1.7, a.colour.with_alpha(alpha));
            c.fill_circle(tip.0, tip.1, 2.0 + 0.9 * near, a.colour.with_alpha(alpha));
            if a.colour == BLUE {
                z_tip = Some((tip, alpha));
            }
        } else {
            // negative ends are short faint stubs
            let stub = Seen {
                x: a.end.x * 0.34,
                y: a.end.y * 0.34,
                z: a.end.z,
            };
            c.line(
                (mid, mid),
                at(mid, radius, stub),
                1.2,
                a.colour.with_alpha(0.34 * alpha),
            );
        }
    };
    // depth order: the far half of the sphere (rings, then arms) first, the near half over it
    ring(&meridian, false, 1.0, 0.16);
    ring(&horizon, false, 1.0, 0.30);
    for a in arms.iter().filter(|a| a.end.z < 0.0) {
        arm(a);
    }
    ring(&meridian, true, 1.0, 0.26);
    ring(&horizon, true, 1.2, 0.48);
    for a in arms.iter().filter(|a| a.end.z >= 0.0) {
        arm(a);
    }

    // the front letter stays next to the forward tip so that the front is always identifiable
    if let Some(((x, y), alpha)) = z_tip {
        let (dx, dy) = (x - mid, y - mid);
        let len = dx.hypot(dy);
        let (ux, uy) = if len > 4.0 {
            (dx / len, dy / len)
        } else {
            (0.7, -0.7)
        };
        let off = 7.5;
        let (lx, ly) = (x + ux * off, y + uy * off);
        let lim = mid - 8.0;
        let (lx, ly) = {
            let (ox, oy) = (lx - mid, ly - mid);
            let l = ox.hypot(oy);
            if l > lim {
                (mid + ox / l * lim, mid + oy / l * lim)
            } else {
                (lx, ly)
            }
        };
        c.text(
            strings::text(Key::CompassNorth),
            Rect::new(lx - 7.0, ly - 7.0, 14.0, 14.0),
            &c.fonts.compass,
            BLUE.with_alpha(alpha.max(0.65)),
        );
    }
    // where the view points
    c.fill_circle(mid, mid, 1.5, theme::TEXT);
    Ok(())
}

#[cfg(test)]
mod tests;
