//! What the orientation sphere draws, as shapes in drawing order. The three apps only paint them:
//! the numbers, the order and the depth cues are decided here once.
//!
//! Coordinates are in the pixels of a square of the given diameter, the origin at its top left and
//! `y` growing downwards.

use super::{Arm, Axis, RING_SEGMENTS, Seen, arms, horizon, meridian};

/// Colour of a shape. The three axis colours and white are fixed (`Ink::rgb`); the app's own theme
/// gives the other two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    /// The X axis, to the right.
    Red,
    /// The Y axis, up.
    Green,
    /// The Z axis, the front of the video, and its letter.
    Blue,
    /// The silhouette and the great circles.
    White,
    /// The theme's text colour (the centre dot).
    Text,
    /// The theme's hover background (behind the sphere while the pointer is over it).
    HoverBg,
}

impl Ink {
    /// The colour of an ink the core fixes (sRGB, 0 to 1), `None` for the two the theme gives.
    pub fn rgb(self) -> Option<[f32; 3]> {
        match self {
            Ink::Red => Some([1.0, 0.40, 0.40]),
            Ink::Green => Some([0.42, 0.88, 0.48]),
            Ink::Blue => Some([0.42, 0.66, 1.0]),
            Ink::White => Some([1.0, 1.0, 1.0]),
            Ink::Text | Ink::HoverBg => None,
        }
    }
}

/// One thing to paint. `alpha` multiplies the fixed inks; the two theme inks keep their own opacity
/// (the plan gives them 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// A white radial glow at `c`, `alpha` at the centre fading to nothing at `r`.
    Glow { c: (f32, f32), r: f32, alpha: f32 },
    /// A filled disc.
    Disc {
        c: (f32, f32),
        r: f32,
        ink: Ink,
        alpha: f32,
    },
    /// A straight line of `width` pixels.
    Line {
        a: (f32, f32),
        b: (f32, f32),
        width: f32,
        ink: Ink,
        alpha: f32,
    },
    /// The front letter, centred on `c`, in blue.
    Letter { c: (f32, f32), ink: Ink, alpha: f32 },
}

/// A world vector as the viewer sees it, in single precision.
#[derive(Debug, Clone, Copy)]
struct Seen32 {
    x: f32,
    y: f32,
    z: f32,
}

impl From<Seen> for Seen32 {
    fn from(s: Seen) -> Self {
        Seen32 {
            x: s.x as f32,
            y: s.y as f32,
            z: s.z as f32,
        }
    }
}

/// Where the sphere's drawing is centred and how big it is.
#[derive(Clone, Copy)]
struct Frame {
    mid: f32,
    radius: f32,
}

impl Frame {
    /// The point of a seen vector.
    fn at(self, s: Seen32) -> (f32, f32) {
        (self.mid + s.x * self.radius, self.mid - s.y * self.radius)
    }

    fn centre(self) -> (f32, f32) {
        (self.mid, self.mid)
    }
}

/// The segments of a great circle that lie on the near half (`front`) or on the far half, which is
/// dashed: every second segment is left out.
fn ring(out: &mut Vec<Shape>, f: Frame, points: &[Seen], front: bool, width: f32, alpha: f32) {
    for (i, w) in points.windows(2).enumerate() {
        let (a, b) = (Seen32::from(w[0]), Seen32::from(w[1]));
        let near = (a.z + b.z) * 0.5 >= 0.0;
        if near != front || (!front && i % 2 == 1) {
            continue;
        }
        out.push(Shape::Line {
            a: f.at(a),
            b: f.at(b),
            width,
            ink: Ink::White,
            alpha,
        });
    }
}

/// One axis half: a line and a dot at the tip for the positive one (whose tip is returned for the
/// front axis, with its alpha), a short faint stub for the negative one.
fn arm(out: &mut Vec<Shape>, f: Frame, a: &Arm) -> Option<((f32, f32), f32)> {
    let end = Seen32::from(a.end);
    let ink = match a.axis {
        Axis::X => Ink::Red,
        Axis::Y => Ink::Green,
        Axis::Z => Ink::Blue,
    };
    // 0 far .. 1 near
    let near = (end.z * 0.5 + 0.5).clamp(0.0, 1.0);
    let alpha = 0.55 + 0.45 * near;
    if a.positive {
        let tip = f.at(end);
        out.push(Shape::Line {
            a: f.centre(),
            b: tip,
            width: 1.7,
            ink,
            alpha,
        });
        out.push(Shape::Disc {
            c: tip,
            r: 2.0 + 0.9 * near,
            ink,
            alpha,
        });
        (a.axis == Axis::Z).then_some((tip, alpha))
    } else {
        let stub = Seen32 {
            x: end.x * 0.34,
            y: end.y * 0.34,
            z: end.z,
        };
        out.push(Shape::Line {
            a: f.centre(),
            b: f.at(stub),
            width: 1.2,
            ink,
            alpha: 0.34 * alpha,
        });
        None
    }
}

/// The shapes of the sphere for a view turned by `yaw`, `pitch` and `roll` (degrees), in the order to
/// paint them: the hover disc when `hot`, the glow, the silhouette, then the far half of the sphere (its
/// circles, then its axes) and the near half over it, the front letter and the centre dot.
pub fn plan(yaw: f64, pitch: f64, roll: f64, diameter: f32, hot: bool) -> Vec<Shape> {
    let mid = diameter / 2.0;
    let f = Frame {
        mid,
        radius: mid * 0.70,
    };
    let mut out = Vec::with_capacity(160);
    if hot {
        out.push(Shape::Disc {
            c: f.centre(),
            r: mid - 1.5,
            ink: Ink::HoverBg,
            alpha: 1.0,
        });
    }
    // a soft light from the upper left, so the disc reads as a ball
    out.push(Shape::Glow {
        c: (mid * 0.78, mid * 0.74),
        r: mid * 1.15,
        alpha: 0.10,
    });
    for i in 0..RING_SEGMENTS {
        let a = i as f32 / RING_SEGMENTS as f32 * std::f32::consts::TAU;
        let b = (i + 1) as f32 / RING_SEGMENTS as f32 * std::f32::consts::TAU;
        out.push(Shape::Line {
            a: (mid + a.cos() * f.radius, mid - a.sin() * f.radius),
            b: (mid + b.cos() * f.radius, mid - b.sin() * f.radius),
            width: 1.0,
            ink: Ink::White,
            alpha: 0.20,
        });
    }
    let horizon = horizon(yaw, pitch, roll);
    let meridian = meridian(yaw, pitch, roll);
    let arms = arms(yaw, pitch, roll);
    let far = |a: &&Arm| (a.end.z as f32) < 0.0;
    let mut front_tip = None;
    ring(&mut out, f, &meridian, false, 1.0, 0.16);
    ring(&mut out, f, &horizon, false, 1.0, 0.30);
    for a in arms.iter().filter(far) {
        front_tip = arm(&mut out, f, a).or(front_tip);
    }
    ring(&mut out, f, &meridian, true, 1.0, 0.26);
    ring(&mut out, f, &horizon, true, 1.2, 0.48);
    for a in arms.iter().filter(|a| !far(a)) {
        front_tip = arm(&mut out, f, a).or(front_tip);
    }
    // the front letter stays next to the forward tip so that the front is always identifiable
    if let Some(((x, y), alpha)) = front_tip {
        let (dx, dy) = (x - mid, y - mid);
        let len = dx.hypot(dy);
        let (ux, uy) = if len > 4.0 {
            (dx / len, dy / len)
        } else {
            (0.7, -0.7)
        };
        let off = 7.5;
        let (mut lx, mut ly) = (x + ux * off, y + uy * off);
        let lim = mid - 8.0;
        let (ox, oy) = (lx - mid, ly - mid);
        let l = ox.hypot(oy);
        if l > lim {
            (lx, ly) = (mid + ox / l * lim, mid + oy / l * lim);
        }
        out.push(Shape::Letter {
            c: (lx, ly),
            ink: Ink::Blue,
            alpha: alpha.max(0.65),
        });
    }
    out.push(Shape::Disc {
        c: f.centre(),
        r: 1.5,
        ink: Ink::Text,
        alpha: 1.0,
    });
    out
}

#[cfg(test)]
mod tests;
