//! The colours of the base picture: its primaries from the ICC profile, and the matrix that takes
//! them to BT.2020, the primaries the HDR picture is written in. The transfer curve is always the
//! sRGB one: every profile a phone embeds (sRGB, Display P3) uses it.

type Matrix = [[f64; 3]; 3];

/// Chromaticities `(x, y)` of the primaries and the white point.
struct Primaries {
    red: (f64, f64),
    green: (f64, f64),
    blue: (f64, f64),
    white: (f64, f64),
}

const D65: (f64, f64) = (0.3127, 0.3290);
/// The white point of the profile connection space.
const D50: (f64, f64) = (0.3457, 0.3585);
const SRGB: Primaries = Primaries {
    red: (0.640, 0.330),
    green: (0.300, 0.600),
    blue: (0.150, 0.060),
    white: D65,
};
const BT2020: Primaries = Primaries {
    red: (0.708, 0.292),
    green: (0.170, 0.797),
    blue: (0.131, 0.046),
    white: D65,
};
const ICC_NAME: &[u8] = b"ICC_PROFILE\0";
/// Largest profile put together from its chunks.
const MAX_PROFILE: usize = 8 * 1024 * 1024;

fn xyz_of(xy: (f64, f64)) -> [f64; 3] {
    [xy.0 / xy.1, 1.0, (1.0 - xy.0 - xy.1) / xy.1]
}

fn mul(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

fn apply(m: &Matrix, v: [f64; 3]) -> [f64; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

fn invert(m: &Matrix) -> Option<Matrix> {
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
fn rgb_to_xyz(p: &Primaries) -> Option<Matrix> {
    let columns = [p.red, p.green, p.blue].map(xyz_of);
    let m: Matrix = std::array::from_fn(|i| std::array::from_fn(|j| columns[j][i]));
    let scale = apply(&invert(&m)?, xyz_of(p.white));
    Some(std::array::from_fn(|i| {
        std::array::from_fn(|j| m[i][j] * scale[j])
    }))
}

/// The Bradford adaptation of XYZ from the white point D65 to D50.
fn d65_to_d50() -> Option<Matrix> {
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

fn narrow(m: &Matrix) -> [[f32; 3]; 3] {
    m.map(|row| row.map(|v| v as f32))
}

/// The matrix from linear RGB of the base picture to linear BT.2020, for a picture with the ICC
/// profile `icc` (the whole profile, if the file has one). sRGB when there is none or it holds no
/// matrix of colorants (a table-based or gray profile).
pub(super) fn matrix_to_bt2020(icc: Option<&[u8]>) -> [[f32; 3]; 3] {
    let from_profile = icc.and_then(profile_colorants).and_then(|colorants| {
        let to_2020_d50 = mul(&d65_to_d50()?, &rgb_to_xyz(&BT2020)?);
        Some(mul(&invert(&to_2020_d50)?, &colorants))
    });
    let matrix = from_profile.or_else(|| {
        let srgb = rgb_to_xyz(&SRGB)?;
        Some(mul(&invert(&rgb_to_xyz(&BT2020)?)?, &srgb))
    });
    // The standards' own numbers can always be inverted: the fallback is the sRGB matrix.
    narrow(&matrix.unwrap_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        b.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// The tag `name` of the profile: its data.
fn tag<'a>(profile: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let count = usize::try_from(be32(profile, 128)?).ok()?.min(256);
    (0..count).find_map(|i| {
        let entry = 132 + i * 12;
        if profile.get(entry..entry + 4)? != name {
            return None;
        }
        let start = usize::try_from(be32(profile, entry + 4)?).ok()?;
        let len = usize::try_from(be32(profile, entry + 8)?).ok()?;
        profile.get(start..start.checked_add(len)?)
    })
}

/// The colorants of a matrix profile, as the columns of the matrix from its linear RGB to XYZ
/// (D50). `None` for anything else, or numbers that are no primaries.
fn profile_colorants(profile: &[u8]) -> Option<Matrix> {
    if profile.get(16..20)? != b"RGB " || profile.get(20..24)? != b"XYZ " {
        return None;
    }
    let mut columns = [[0.0; 3]; 3];
    for (column, name) in columns.iter_mut().zip([b"rXYZ", b"gXYZ", b"bXYZ"]) {
        let data = tag(profile, name)?;
        if data.get(..4)? != b"XYZ " {
            return None;
        }
        for (i, v) in column.iter_mut().enumerate() {
            *v = f64::from(be32(data, 8 + i * 4)? as i32) / 65_536.0;
        }
    }
    let m: Matrix = std::array::from_fn(|i| std::array::from_fn(|j| columns[j][i]));
    // Colorants of a real profile add up to the white of the connection space.
    let white = apply(&m, [1.0; 3]);
    let d50 = xyz_of(D50);
    let near = (0..3).all(|i| (white[i] - d50[i]).abs() < 0.05);
    (near && invert(&m).is_some()).then_some(m)
}

/// The ICC profile put together from the `ICC_PROFILE` APP2 segments of a JPEG (each: the name, the
/// number of the chunk from 1, how many there are, the data). `None` when a chunk is missing, or
/// they disagree.
pub(super) fn join_profile<'a>(segments: impl Iterator<Item = &'a [u8]>) -> Option<Vec<u8>> {
    let mut chunks: Vec<(u8, &[u8])> = Vec::new();
    let mut total = None;
    for segment in segments {
        let rest = segment.strip_prefix(ICC_NAME)?;
        let (&number, rest) = rest.split_first()?;
        let (&count, data) = rest.split_first()?;
        if total.replace(count).is_some_and(|c| c != count) || chunks.len() >= 255 {
            return None;
        }
        chunks.push((number, data));
    }
    chunks.sort_by_key(|(number, _)| *number);
    let count = usize::from(total?);
    let in_order = chunks.len() == count
        && chunks
            .iter()
            .enumerate()
            .all(|(i, (number, _))| usize::from(*number) == i + 1);
    if !in_order {
        return None;
    }
    let profile: Vec<u8> = chunks
        .into_iter()
        .flat_map(|(_, data)| data.to_vec())
        .collect();
    (profile.len() <= MAX_PROFILE).then_some(profile)
}
