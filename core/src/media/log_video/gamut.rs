//! The colour gamuts of the log formats and the matrices that bring them to Rec.709.
//!
//! The matrices are derived from the published primaries and the D65 white point, so every one of them keeps
//! neutral colours neutral.

/// CIE 1931 xy chromaticities of the three primaries and the white point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Primaries {
    pub red: [f64; 2],
    pub green: [f64; 2],
    pub blue: [f64; 2],
    pub white: [f64; 2],
}

/// D65, the white point of every gamut here.
pub const D65: [f64; 2] = [0.3127, 0.3290];

pub type Matrix = [[f64; 3]; 3];

/// A gamut a log format records in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gamut {
    Rec709,
    Rec2020,
    /// Sony S-Gamut3 (the same primaries as S-Gamut).
    SGamut3,
    /// Sony S-Gamut3.Cine.
    SGamut3Cine,
    /// Panasonic V-Gamut.
    VGamut,
    /// DJI D-Gamut.
    DGamut,
}

impl Gamut {
    pub fn primaries(self) -> Primaries {
        let (red, green, blue) = match self {
            // ITU-R BT.709.
            Gamut::Rec709 => ([0.640, 0.330], [0.300, 0.600], [0.150, 0.060]),
            // ITU-R BT.2020; Apple Log uses these primaries.
            Gamut::Rec2020 => ([0.708, 0.292], [0.170, 0.797], [0.131, 0.046]),
            // Sony, "Technical Summary for S-Gamut3.Cine/S-Gamut3/S-Log3".
            Gamut::SGamut3 => ([0.730, 0.280], [0.140, 0.855], [0.100, -0.050]),
            Gamut::SGamut3Cine => ([0.766, 0.275], [0.225, 0.800], [0.089, -0.087]),
            // Panasonic, "VARICAM V-Log/V-Gamut" reference manual.
            Gamut::VGamut => ([0.730, 0.280], [0.165, 0.840], [0.100, -0.030]),
            // DJI, "D-Log and D-Gamut" white paper.
            Gamut::DGamut => ([0.710, 0.310], [0.210, 0.880], [0.090, -0.080]),
        };
        Primaries {
            red,
            green,
            blue,
            white: D65,
        }
    }

    /// The matrix from linear light in this gamut to linear Rec.709.
    pub fn to_rec709(self) -> Matrix {
        if self == Gamut::Rec709 {
            return IDENTITY;
        }
        multiply(
            &invert(&rgb_to_xyz(&Gamut::Rec709.primaries())),
            &rgb_to_xyz(&self.primaries()),
        )
    }
}

pub const IDENTITY: Matrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// The matrix from linear RGB of `p` to CIE XYZ.
pub fn rgb_to_xyz(p: &Primaries) -> Matrix {
    let xyz = |xy: [f64; 2]| [xy[0] / xy[1], 1.0, (1.0 - xy[0] - xy[1]) / xy[1]];
    let (r, g, b, w) = (xyz(p.red), xyz(p.green), xyz(p.blue), xyz(p.white));
    // The primaries as columns; their weights make the sum equal the white point.
    let columns = [[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]];
    let s = apply(&invert(&columns), w);
    [
        [r[0] * s[0], g[0] * s[1], b[0] * s[2]],
        [r[1] * s[0], g[1] * s[1], b[1] * s[2]],
        [r[2] * s[0], g[2] * s[1], b[2] * s[2]],
    ]
}

pub fn apply(m: &Matrix, v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

pub fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [[0.0; 3]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

/// Inverse of a 3x3 matrix. The matrices here come from fixed primaries, so they are never singular.
pub fn invert(m: &Matrix) -> Matrix {
    let c =
        |r0: usize, c0: usize, r1: usize, c1: usize| m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0];
    let det = m[0][0] * c(1, 1, 2, 2) - m[0][1] * c(1, 0, 2, 2) + m[0][2] * c(1, 0, 2, 1);
    [
        [
            c(1, 1, 2, 2) / det,
            -c(0, 1, 2, 2) / det,
            c(0, 1, 1, 2) / det,
        ],
        [
            -c(1, 0, 2, 2) / det,
            c(0, 0, 2, 2) / det,
            -c(0, 0, 1, 2) / det,
        ],
        [
            c(1, 0, 2, 1) / det,
            -c(0, 0, 2, 1) / det,
            c(0, 0, 1, 1) / det,
        ],
    ]
}
