//! Where a direction lands in a GoPro MAX frame and back: the reference of the cubemap shader
//! (`core/shaders/equirect.glsl`, `eq_mode` 2), used by the tests.
//!
//! The frame is the two video tracks side by side. World frame as in the 360 view: x right, y up,
//! z forward (out of the front face).

use super::{EacLayout, MARGIN, OVERLAP};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Left,
    Front,
    Right,
    Down,
    Back,
    Up,
}

type Vec3 = [f64; 3];

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Face {
    pub const ALL: [Face; 6] = [
        Face::Left,
        Face::Front,
        Face::Right,
        Face::Down,
        Face::Back,
        Face::Up,
    ];

    /// The video track (strip) that holds the face: 0 or 1.
    pub fn strip(self) -> usize {
        usize::from(matches!(self, Face::Down | Face::Back | Face::Up))
    }

    /// The axis out of the face, the direction of growing column and that of growing `q` (up in
    /// the strip, which is the top of the picture).
    fn frame(self) -> (Vec3, Vec3, Vec3) {
        match self {
            Face::Left => ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
            Face::Front => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            Face::Right => ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
            Face::Down => ([0.0, -1.0, 0.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0]),
            Face::Back => ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
            Face::Up => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        }
    }

    /// The face a direction belongs to: the one it points into most.
    pub fn of(d: Vec3) -> Face {
        let (x, y, z) = (d[0].abs(), d[1].abs(), d[2].abs());
        if z >= x && z >= y {
            if d[2] > 0.0 { Face::Front } else { Face::Back }
        } else if x >= y {
            if d[0] > 0.0 { Face::Right } else { Face::Left }
        } else if d[1] > 0.0 {
            Face::Up
        } else {
            Face::Down
        }
    }

    /// First column and width of the face in its strip, and whether it is two halves around a
    /// stitch line (the outer faces of a strip).
    fn slot(self, layout: &EacLayout) -> (f64, f64, bool) {
        let faces = layout.faces();
        let (index, seam) = match self {
            Face::Left | Face::Down => (0, true),
            Face::Front | Face::Back => (1, false),
            Face::Right | Face::Up => (2, true),
        };
        let (x0, w) = faces[index];
        (f64::from(x0), f64::from(w), seam)
    }
}

/// A place in a strip, in pixels: `col` across the strip (0 to its width), `row` down (0 to its height).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pixel {
    pub strip: usize,
    pub col: f64,
    pub row: f64,
}

/// Where a direction is read in the frame. Faces with two halves have the picture twice around the
/// stitch line: `other` is the position in the other half, set only there (the shader blends them).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Located {
    pub face: Face,
    pub pixel: Pixel,
    pub other: Option<Pixel>,
}

/// Where `d` (any non-zero direction) is read: the face it points into.
pub fn locate(layout: &EacLayout, d: Vec3) -> Located {
    locate_in(layout, Face::of(d), d).expect("the dominant face always sees the direction")
}

/// Where `d` is read in `face`, `None` when it is outside what the face holds (more than its margin
/// beyond the quarter turn, or behind it). The centre faces hold 16 pixels beyond their quarter turn.
pub fn locate_in(layout: &EacLayout, face: Face, d: Vec3) -> Option<Located> {
    let (a, r, u) = face.frame();
    let c = dot(d, a);
    if c <= 0.0 {
        return None;
    }
    let half = f64::from(layout.core) / 2.0;
    let p = (dot(d, r) / c).atan() * 4.0 / std::f64::consts::PI;
    let q = (dot(d, u) / c).atan() * 4.0 / std::f64::consts::PI;
    let row = f64::from(layout.height) / 2.0 - q * half;
    let (x0, w, seam) = face.slot(layout);
    let strip = face.strip();
    let at = |col: f64| Pixel { strip, col, row };
    let reach = 1.0 + f64::from(MARGIN) / half;
    let (pixel, other) = if seam {
        if p.abs() > 1.0 + 1e-9 {
            return None;
        }
        let along = (p + 1.0) * half;
        let overlap = f64::from(OVERLAP) / 2.0;
        let second = x0 + along + f64::from(OVERLAP);
        let near_stitch = (along - half).abs() <= overlap;
        let (first, second) = (at(x0 + along), at(second));
        if along < half {
            (first, near_stitch.then_some(second))
        } else {
            (second, near_stitch.then_some(first))
        }
    } else {
        if p.abs() > reach {
            return None;
        }
        (at(x0 + w / 2.0 + p * half), None)
    };
    (q.abs() <= reach).then_some(Located { face, pixel, other })
}

/// The direction read at `pixel` (unit vector), `None` outside the strip's faces.
pub fn direction(layout: &EacLayout, pixel: Pixel) -> Option<Vec3> {
    let width = f64::from(layout.width());
    if pixel.strip > 1 || !(0.0..width).contains(&pixel.col) {
        return None;
    }
    let face = Face::ALL
        .iter()
        .copied()
        .filter(|f| f.strip() == pixel.strip)
        .find(|f| {
            let (x0, w, _) = f.slot(layout);
            pixel.col >= x0 && pixel.col < x0 + w
        })?;
    direction_in(layout, face, pixel)
}

/// The direction read at `pixel` taken as a position in `face`, which may sit on its edge (a pixel
/// column belongs to the face on its left at the end of the face). `None` when the pixel is not
/// on `face`'s strip or lies outside its columns.
pub fn direction_in(layout: &EacLayout, face: Face, pixel: Pixel) -> Option<Vec3> {
    let half = f64::from(layout.core) / 2.0;
    let (x0, w, seam) = face.slot(layout);
    if pixel.strip != face.strip() || pixel.col < x0 || pixel.col > x0 + w {
        return None;
    }
    let along = if seam {
        let local = pixel.col - x0;
        if local < w / 2.0 {
            local
        } else {
            local - f64::from(OVERLAP)
        }
    } else {
        pixel.col - x0 - w / 2.0 + half
    };
    let p = (along - half) / half;
    let q = (f64::from(layout.height) / 2.0 - pixel.row) / half;
    let (a, r, u) = face.frame();
    let (tp, tq) = (
        (p * std::f64::consts::FRAC_PI_4).tan(),
        (q * std::f64::consts::FRAC_PI_4).tan(),
    );
    let d = [
        a[0] + tp * r[0] + tq * u[0],
        a[1] + tp * r[1] + tq * u[1],
        a[2] + tp * r[2] + tq * u[2],
    ];
    let n = dot(d, d).sqrt();
    Some([d[0] / n, d[1] / n, d[2] / n])
}
