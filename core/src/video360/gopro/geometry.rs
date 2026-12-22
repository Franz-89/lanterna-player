//! The EAC strip constants and layout of a GoPro MAX frame (the single source of truth for them),
//! and, in tests only, the CPU model of where a direction lands in the frame and back. The
//! cubemap rendering in `core/shaders/equirect.glsl` and the host sphere passes is the production
//! copy of that maths; the model checks it.
//!
//! The frame is the two video tracks side by side. World frame as in the 360 view: x right, y up,
//! z forward (out of the front face).

/// Size of each video track in the only recognised mode.
pub const TRACK_SIZE: (u32, u32) = (4096, 1344);

/// Pixels the two halves of an outer face repeat around the stitch line.
pub const OVERLAP: u32 = 64;

/// Width of the margin of the centre face, each side, and top and bottom of the strip.
pub const MARGIN: u32 = 16;

/// The pixel geometry of one strip (one video track) of height `height`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EacLayout {
    /// Pixels per quarter turn: the face core, `height - 2 * margin`.
    pub core: u32,
    pub height: u32,
    /// Margin on each side of a centre face, and top and bottom of the strip.
    pub margin: u32,
    /// Pixels the two halves of an outer face repeat around the stitch line.
    pub overlap: u32,
}

impl EacLayout {
    /// The layout of a strip of `size`, `None` for sizes that are not a measured mode.
    pub const fn for_track(size: (u32, u32)) -> Option<EacLayout> {
        if size.0 == TRACK_SIZE.0 && size.1 == TRACK_SIZE.1 {
            Some(EacLayout {
                core: size.1 - 2 * MARGIN,
                height: size.1,
                margin: MARGIN,
                overlap: OVERLAP,
            })
        } else {
            None
        }
    }

    /// The layout of the only recognised mode (5.6K).
    pub const fn max_5k() -> EacLayout {
        EacLayout {
            core: TRACK_SIZE.1 - 2 * MARGIN,
            height: TRACK_SIZE.1,
            margin: MARGIN,
            overlap: OVERLAP,
        }
    }

    /// Column of the first pixel of the three faces, and the width of each.
    pub fn faces(&self) -> [(u32, u32); 3] {
        let outer = self.core + self.overlap;
        let centre = self.core + 2 * self.margin;
        [(0, outer), (outer, centre), (outer + centre, outer)]
    }

    /// Width of one strip.
    pub const fn width(&self) -> u32 {
        3 * self.core + 2 * self.overlap + 2 * self.margin
    }

    /// Size of the two-strip frame (`width * 2`, `height`).
    pub const fn frame_size(&self) -> (u32, u32) {
        (2 * self.width(), self.height)
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Left,
    Front,
    Right,
    Down,
    Back,
    Up,
}

#[cfg(test)]
type Vec3 = [f64; 3];

#[cfg(test)]
fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[cfg(test)]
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
    pub fn frame(self) -> (Vec3, Vec3, Vec3) {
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
    pub fn slot(self, layout: &EacLayout) -> (f64, f64, bool) {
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

#[cfg(test)]
/// A place in a strip, in pixels: `col` across the strip (0 to its width), `row` down (0 to its height).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pixel {
    pub strip: usize,
    pub col: f64,
    pub row: f64,
}

#[cfg(test)]
/// Where a direction is read in the frame. Faces with two halves have the picture twice around the
/// stitch line: `other` is the position in the other half, set only there (the shader blends them).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Located {
    pub face: Face,
    pub pixel: Pixel,
    pub other: Option<Pixel>,
}

#[cfg(test)]
/// Where `d` (any non-zero direction) is read: the face it points into.
pub fn locate(layout: &EacLayout, d: Vec3) -> Located {
    locate_in(layout, Face::of(d), d).expect("the dominant face always sees the direction")
}

#[cfg(test)]
/// Where `d` is read in `face`, `None` when it is outside what the face holds (more than its margin
/// beyond the quarter turn, or behind it). The centre faces hold `layout.margin` pixels beyond their quarter turn.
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
    let reach = 1.0 + f64::from(layout.margin) / half;
    let (pixel, other) = if seam {
        if p.abs() > 1.0 + 1e-9 {
            return None;
        }
        let along = (p + 1.0) * half;
        let overlap = f64::from(layout.overlap) / 2.0;
        let second = x0 + along + f64::from(layout.overlap);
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

#[cfg(test)]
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

#[cfg(test)]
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
            local - f64::from(layout.overlap)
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
