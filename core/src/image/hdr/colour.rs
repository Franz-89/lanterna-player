//! The colours of the base picture: its primaries from the ICC profile, and the matrix that takes
//! them to BT.2020, the primaries the HDR picture is written in. The transfer curve is always the
//! sRGB one: every profile a phone embeds (sRGB, Display P3) uses it.

use crate::common::binary::bytes::be32;
use crate::image::matrix::{
    D50, D65, DISPLAY_P3, Matrix, Primaries, SRGB, apply, d65_to_d50, invert, mul, narrow,
    rgb_to_xyz, xyz_of,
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

/// The matrix from linear RGB of the base picture to linear BT.2020, for a picture with the ICC
/// profile `icc` (the whole profile, if the file has one). sRGB when there is none or it holds no
/// matrix of colorants (a table-based or gray profile).
pub(super) fn matrix_to_bt2020(icc: Option<&[u8]>) -> [[f32; 3]; 3] {
    let from_profile = icc.and_then(profile_colorants).and_then(|colorants| {
        let to_2020_d50 = mul(&d65_to_d50()?, &rgb_to_xyz(&BT2020)?);
        Some(mul(&invert(&to_2020_d50)?, &colorants))
    });
    from_profile.map_or_else(|| between(&SRGB), |m| narrow(&m))
}

/// The same for a picture that names its primaries with a code point of ITU-T H.273: Display P3,
/// BT.2020, else sRGB.
pub(super) fn matrix_of_primaries(code: u8) -> [[f32; 3]; 3] {
    between(match code {
        9 => &BT2020,
        12 => &DISPLAY_P3,
        _ => &SRGB,
    })
}

/// From linear RGB of the primaries `from`, with the white of BT.2020, to linear BT.2020.
fn between(from: &Primaries) -> [[f32; 3]; 3] {
    let matrix = (|| {
        let from = rgb_to_xyz(from)?;
        Some(mul(&invert(&rgb_to_xyz(&BT2020)?)?, &from))
    })();
    // The standards' own numbers can always be inverted.
    narrow(&matrix.unwrap_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]))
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
pub(crate) fn join_profile<'a>(segments: impl Iterator<Item = &'a [u8]>) -> Option<Vec<u8>> {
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
