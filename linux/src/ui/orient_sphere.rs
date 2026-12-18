//! The 360 orientation sphere: a round glass widget showing the three world axes as seen from the
//! viewer. The world frame is rotated by the current view (yaw, pitch, roll), so the centre of the
//! disc is where the video looks: X (right, red), Y (up, green) and Z (the front of the video, blue).
//! Same picture as the Windows one (`windows/src/ui/orient_sphere.rs`).

use gtk::prelude::*;
use gtk::{graphene, gsk};

use super::layout::Rect;
use super::paint::{Align, Font, Painter, graphene_rect, rgba};
use crate::strings;
use crate::theme::{self, Color};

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

/// A world vector as the viewer sees it: `x` to the right, `y` up (both on the screen, y up here)
/// and `z` along the line of sight: positive is ahead, in the half of the sphere being looked at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// World axes: X to the right of the video, Y up, Z its front (yaw 0, pitch 0).
pub const AXIS_X: [f32; 3] = [1.0, 0.0, 0.0];
pub const AXIS_Y: [f32; 3] = [0.0, 1.0, 0.0];
pub const AXIS_Z: [f32; 3] = [0.0, 0.0, 1.0];

/// Orthographic view of the world vector `v` from a camera turned by `view`. This is the inverse of
/// the rotations the shader applies to a ray (roll about the line of sight, then pitch, then yaw).
pub fn project(view: &OrientView, v: [f32; 3]) -> Seen {
    let [mut x, mut y, mut z] = v;
    let (sy, cy) = view.yaw.to_radians().sin_cos();
    (x, z) = (cy * x - sy * z, sy * x + cy * z);
    let (sp, cp) = view.pitch.to_radians().sin_cos();
    (y, z) = (cp * y - sp * z, sp * y + cp * z);
    let (sr, cr) = view.roll.to_radians().sin_cos();
    (x, y) = (cr * x - sr * y, sr * x + cr * y);
    Seen { x, y, z }
}

/// Screen point of a seen vector for a sphere of `radius` around `(cx, cy)`.
fn at((cx, cy): (f32, f32), radius: f32, s: Seen) -> (f32, f32) {
    (cx + s.x * radius, cy - s.y * radius)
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

/// Segments `(from, to)` of a closed curve in the seen frame, `n` steps round.
fn circle(view: &OrientView, point: impl Fn(f32) -> [f32; 3], n: usize) -> Vec<(Seen, Seen)> {
    let pts: Vec<Seen> = (0..=n)
        .map(|i| project(view, point(i as f32 / n as f32 * std::f32::consts::TAU)))
        .collect();
    pts.windows(2).map(|w| (w[0], w[1])).collect()
}

/// Straight line from `a` to `b` with flat ends, as Direct2D draws it on Windows.
fn line(p: &Painter, a: (f32, f32), b: (f32, f32), width: f32, c: Color) {
    let path = gsk::PathBuilder::new();
    path.move_to(a.0, a.1);
    path.line_to(b.0, b.1);
    p.snap
        .append_stroke(&path.to_path(), &gsk::Stroke::new(width), &rgba(c));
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

/// Draws the sphere content in `r` (the glass is drawn by the caller).
pub fn draw(p: &Painter, r: Rect, view: OrientView, hot: bool) {
    let mid = r.w / 2.0;
    let centre = r.center();
    let (cx, cy) = centre;
    if hot {
        p.fill_circle(cx, cy, mid - 1.5, theme::HOVER_BG);
    }
    // a soft light from the upper left, so the disc reads as a ball
    glow(
        p,
        r,
        (r.x + mid * 0.78, r.y + mid * 0.74),
        mid * 1.15,
        Color::white(0.10),
    );

    let radius = mid * 0.70;
    let edge = Color::white(1.0);
    // silhouette of the sphere
    let rim = 72;
    for i in 0..rim {
        let a = i as f32 / rim as f32 * std::f32::consts::TAU;
        let b = (i + 1) as f32 / rim as f32 * std::f32::consts::TAU;
        line(
            p,
            (cx + a.cos() * radius, cy - a.sin() * radius),
            (cx + b.cos() * radius, cy - b.sin() * radius),
            1.0,
            edge.with_alpha(0.20),
        );
    }

    // great circles: the horizon (equator) and one meridian through the front and the top
    let horizon = circle(&view, |t| [t.cos(), 0.0, t.sin()], 72);
    let meridian = circle(&view, |t| [0.0, t.sin(), t.cos()], 72);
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
            line(
                p,
                at(centre, radius, *a),
                at(centre, radius, *b),
                width,
                edge.with_alpha(alpha),
            );
        }
    };
    let mut arms: Vec<Arm> = Vec::new();
    for (axis, colour) in [(AXIS_X, RED), (AXIS_Y, GREEN), (AXIS_Z, BLUE)] {
        arms.push(Arm {
            end: project(&view, axis),
            colour,
            positive: true,
        });
        arms.push(Arm {
            end: project(&view, axis.map(|v| -v)),
            colour,
            positive: false,
        });
    }
    arms.sort_by(|a, b| a.end.z.total_cmp(&b.end.z));
    let mut z_tip = None;
    let mut arm = |a: &Arm| {
        // 0 far .. 1 near
        let near = (a.end.z * 0.5 + 0.5).clamp(0.0, 1.0);
        let alpha = 0.55 + 0.45 * near;
        if a.positive {
            let tip = at(centre, radius, a.end);
            line(p, centre, tip, 1.7, a.colour.with_alpha(alpha));
            p.fill_circle(tip.0, tip.1, 2.0 + 0.9 * near, a.colour.with_alpha(alpha));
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
            line(
                p,
                centre,
                at(centre, radius, stub),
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
        let (dx, dy) = (x - cx, y - cy);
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
            let (ox, oy) = (lx - cx, ly - cy);
            let l = ox.hypot(oy);
            if l > lim {
                (cx + ox / l * lim, cy + oy / l * lim)
            } else {
                (lx, ly)
            }
        };
        p.text(
            strings::compass_north(),
            Rect::new(lx - 7.0, ly - 7.0, 14.0, 14.0),
            Align::Center,
            FONT,
            BLUE.with_alpha(alpha.max(0.65)),
        );
    }
    // where the view points
    p.fill_circle(cx, cy, 1.5, theme::TEXT);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(yaw: f32, pitch: f32, roll: f32) -> OrientView {
        OrientView {
            yaw,
            pitch,
            roll,
            fov: 90.0,
        }
    }

    fn near(a: Seen, x: f32, y: f32, z: f32) {
        assert!(
            (a.x - x).abs() < 1e-5 && (a.y - y).abs() < 1e-5 && (a.z - z).abs() < 1e-5,
            "{a:?} != ({x}, {y}, {z})"
        );
    }

    #[test]
    fn forward_view_puts_z_at_the_centre_ahead() {
        let v = view(0.0, 0.0, 0.0);
        near(project(&v, AXIS_X), 1.0, 0.0, 0.0);
        near(project(&v, AXIS_Y), 0.0, 1.0, 0.0);
        near(project(&v, AXIS_Z), 0.0, 0.0, 1.0);
    }

    #[test]
    fn turning_right_swings_the_front_to_the_left() {
        near(project(&view(90.0, 0.0, 0.0), AXIS_Z), -1.0, 0.0, 0.0);
        near(project(&view(90.0, 0.0, 0.0), AXIS_X), 0.0, 0.0, 1.0);
        near(project(&view(180.0, 0.0, 0.0), AXIS_Z), 0.0, 0.0, -1.0);
        near(project(&view(180.0, 0.0, 0.0), AXIS_X), -1.0, 0.0, 0.0);
        near(project(&view(-90.0, 0.0, 0.0), AXIS_Z), 1.0, 0.0, 0.0);
    }

    #[test]
    fn looking_up_tilts_the_up_axis_towards_the_centre() {
        near(project(&view(0.0, 90.0, 0.0), AXIS_Y), 0.0, 0.0, 1.0);
        near(project(&view(0.0, 90.0, 0.0), AXIS_Z), 0.0, -1.0, 0.0);
        near(project(&view(0.0, -90.0, 0.0), AXIS_Y), 0.0, 0.0, -1.0);
        near(project(&view(0.0, -90.0, 0.0), AXIS_Z), 0.0, 1.0, 0.0);
        let half = project(&view(0.0, 45.0, 0.0), AXIS_Y);
        assert!(half.y > 0.7 && half.z > 0.7);
    }

    #[test]
    fn rolling_the_view_clockwise_turns_the_world_counter_clockwise() {
        // a view rolled clockwise (the shader's +roll) sees the world turn counter-clockwise: the
        // right axis rises
        near(project(&view(0.0, 0.0, 90.0), AXIS_X), 0.0, 1.0, 0.0);
    }

    #[test]
    fn projection_keeps_lengths() {
        let v = view(37.0, -23.0, 11.0);
        for a in [AXIS_X, AXIS_Y, AXIS_Z] {
            let s = project(&v, a);
            assert!((s.x * s.x + s.y * s.y + s.z * s.z - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn widget_sits_top_right_below_the_header() {
        let r = rect(1000.0, 46.0);
        let d = theme::ORIENT_SIZE;
        assert_eq!((r.w, r.h), (d, d));
        assert_eq!(r.y, (46.0 + theme::ORIENT_MARGIN).round());
        assert_eq!(r.x, (1000.0 - d - theme::ORIENT_MARGIN).round());
        assert!(r.contains(r.x + d / 2.0, r.y + d / 2.0));
        assert!(!r.contains(r.x - 1.0, r.y + 5.0));
        assert!(!r.contains(r.x + d + 1.0, r.y + 5.0));
    }
}
