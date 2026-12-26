//! 3x3 matrices for the primaries of colour spaces.

pub(crate) type Matrix = [[f64; 3]; 3];

/// Chromaticities `(x, y)` of the primaries and the white point of a colour space.
pub(crate) struct Primaries {
    pub red: (f64, f64),
    pub green: (f64, f64),
    pub blue: (f64, f64),
    pub white: (f64, f64),
}

pub(crate) const D65: (f64, f64) = (0.3127, 0.3290);
/// The white point of the profile connection space.
pub(crate) const D50: (f64, f64) = (0.3457, 0.3585);

pub(crate) const SRGB: Primaries = Primaries {
    red: (0.640, 0.330),
    green: (0.300, 0.600),
    blue: (0.150, 0.060),
    white: D65,
};
pub(crate) const DISPLAY_P3: Primaries = Primaries {
    red: (0.680, 0.320),
    green: (0.265, 0.690),
    blue: (0.150, 0.060),
    white: D65,
};
pub(crate) const ADOBE_RGB: Primaries = Primaries {
    red: (0.640, 0.330),
    green: (0.210, 0.710),
    blue: (0.150, 0.060),
    white: D65,
};

pub(crate) const BT2020: Primaries = Primaries {
    red: (0.708, 0.292),
    green: (0.170, 0.797),
    blue: (0.131, 0.046),
    white: D65,
};

pub(crate) fn xyz_of(xy: (f64, f64)) -> [f64; 3] {
    [xy.0 / xy.1, 1.0, (1.0 - xy.0 - xy.1) / xy.1]
}

pub(crate) fn mul(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

pub(crate) fn apply(m: &Matrix, v: [f64; 3]) -> [f64; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

pub(crate) fn invert(m: &Matrix) -> Option<Matrix> {
    let cofactor = |r: usize, c: usize| {
        let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
        m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
    };
    let det = m[0][0] * cofactor(0, 0) + m[0][1] * cofactor(0, 1) + m[0][2] * cofactor(0, 2);
    if !det.is_finite() || det.abs() < 1e-9 {
        return None;
    }
    Some(std::array::from_fn(|i| {
        std::array::from_fn(|j| cofactor(j, i) / det)
    }))
}

/// The matrix from linear RGB of `p` to XYZ of its own white point.
pub(crate) fn rgb_to_xyz(p: &Primaries) -> Option<Matrix> {
    let columns = [p.red, p.green, p.blue].map(xyz_of);
    let m: Matrix = std::array::from_fn(|i| std::array::from_fn(|j| columns[j][i]));
    let scale = apply(&invert(&m)?, xyz_of(p.white));
    Some(std::array::from_fn(|i| {
        std::array::from_fn(|j| m[i][j] * scale[j])
    }))
}

/// The Bradford adaptation of XYZ from the white point D65 to D50.
pub(crate) fn d65_to_d50() -> Option<Matrix> {
    const BRADFORD: Matrix = [
        [0.8951, 0.2664, -0.1614],
        [-0.7502, 1.7135, 0.0367],
        [0.0389, -0.0685, 1.0296],
    ];
    let cone = |white: (f64, f64)| apply(&BRADFORD, xyz_of(white));
    let (from, to) = (cone(D65), cone(D50));
    let scale: Matrix = std::array::from_fn(|i| {
        std::array::from_fn(|j| if i == j { to[i] / from[i] } else { 0.0 })
    });
    Some(mul(&invert(&BRADFORD)?, &mul(&scale, &BRADFORD)))
}

pub(crate) fn narrow(m: &Matrix) -> [[f32; 3]; 3] {
    m.map(|row| row.map(|v| v as f32))
}
