//! The colours of a picture as the file says them: an ICC profile, code points (`cICP`) or
//! nothing, which means sRGB. A description that cannot be followed is an error, never a guess.

use crate::error::{CoreError, Result};
use crate::image::edit::{ColorSpace, Transfer, is_sound};
use crate::image::matrix::{
    BT2020, DISPLAY_P3, Matrix, Primaries, SRGB, d65_to_d50, mul, rgb_to_xyz,
};

/// The `cICP` of Display P3 with the sRGB curve, full range.
pub(super) const CICP_DISPLAY_P3: [u8; 4] = [12, 13, 0, 1];

/// How the colours of a picture are described in its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Profile {
    /// Nothing: sRGB.
    None,
    Icc(Vec<u8>),
    /// Code points `[primaries, transfer, matrix, full range]`, written when they say Display P3
    /// or, in a conversion, anything else that is not sRGB.
    Cicp([u8; 4]),
}

fn unsupported(why: &str) -> CoreError {
    CoreError::Unsupported(why.into())
}

/// The colour space and the description to write for a picture that came with `icc` or with
/// `cicp` (a profile counts first).
pub(in crate::image) fn classify(
    icc: Option<Vec<u8>>,
    cicp: Option<[u8; 4]>,
) -> Result<(ColorSpace, Profile)> {
    if let Some(icc) = icc {
        let space = ColorSpace::from_icc(&icc).map_err(CoreError::from)?;
        return Ok((space, Profile::Icc(icc)));
    }
    let Some(cicp) = cicp else {
        return Ok((ColorSpace::srgb(), Profile::None));
    };
    // The transfer curves that are the sRGB one for a picture of 8 or 16 bits, and the primaries
    // of sRGB and its relatives (BT.709, BT.601) or of Display P3.
    let curve = matches!(cicp[1], 1 | 2 | 6 | 13);
    match (cicp[0], curve) {
        (1 | 2 | 5 | 6, true) => Ok((ColorSpace::srgb(), Profile::None)),
        (12, true) => Ok((ColorSpace::display_p3(), Profile::Cicp(CICP_DISPLAY_P3))),
        (_, false) => Err(unsupported(
            "the picture is HDR or has a transfer curve the editor cannot follow",
        )),
        _ => Err(unsupported(
            "the picture has primaries the editor cannot follow",
        )),
    }
}

/// The colours of a picture that is converted: nothing of them stops it but HDR.
pub(in crate::image) struct Followed {
    /// sRGB when what the file says is not followed.
    pub(in crate::image) space: ColorSpace,
    pub(in crate::image) profile: Profile,
    /// Whether `space` is what `profile` says. When it is not, the pixels have the right colours
    /// only in a file that has `profile` too.
    pub(in crate::image) followed: bool,
    /// The file has a profile that is damaged, or not for RGB pictures.
    pub(in crate::image) lost: bool,
}

/// [`classify`] for a conversion.
pub(in crate::image) fn follow(icc: Option<Vec<u8>>, cicp: Option<[u8; 4]>) -> Result<Followed> {
    let as_srgb = |profile: Profile| Followed {
        space: ColorSpace::srgb(),
        followed: profile == Profile::None,
        profile,
        lost: false,
    };
    if let Some(icc) = icc {
        return Ok(match ColorSpace::from_icc(&icc) {
            Ok(space) => Followed {
                space,
                profile: Profile::Icc(icc),
                followed: true,
                lost: false,
            },
            Err(_) if is_sound(&icc) => as_srgb(Profile::Icc(icc)),
            Err(_) => Followed {
                lost: true,
                ..as_srgb(Profile::None)
            },
        });
    }
    let Some([primaries, transfer, ..]) = cicp else {
        return Ok(as_srgb(Profile::None));
    };
    if matches!(transfer, 16 | 18) {
        return Err(unsupported("the picture is HDR"));
    }
    if let Ok((space, profile)) = classify(None, cicp) {
        return Ok(Followed {
            space,
            profile,
            followed: true,
            lost: false,
        });
    }
    let profile = Profile::Cicp([primaries, transfer, 0, 1]);
    Ok(match code_points(primaries, transfer) {
        Some((primaries, transfer)) => Followed {
            space: ColorSpace::from_primaries(primaries, transfer),
            profile,
            followed: true,
            lost: false,
        },
        None => as_srgb(profile),
    })
}

/// What two code points mean, when it is a matrix and a curve known here. The curves of BT.709 and
/// BT.2020 count as that of sRGB, as they do for every picture of 8 or 16 bits.
fn code_points(primaries: u8, transfer: u8) -> Option<(&'static Primaries, Transfer)> {
    let primaries = match primaries {
        1 | 2 | 5 | 6 => &SRGB,
        9 => &BT2020,
        12 => &DISPLAY_P3,
        _ => return None,
    };
    let transfer = match transfer {
        1 | 2 | 6 | 13 | 14 | 15 => Transfer::Srgb,
        4 => Transfer::Gamma(2.2),
        5 => Transfer::Gamma(2.8),
        8 => Transfer::Gamma(1.0),
        _ => return None,
    };
    Some((primaries, transfer))
}

/// The ICC profile to put in a JPEG for `profile`: the one it has, or one generated from the code
/// points; none for those that are not followed.
pub(in crate::image) fn for_jpeg(profile: &Profile) -> Option<Vec<u8>> {
    match profile {
        Profile::None => None,
        Profile::Icc(icc) => Some(icc.clone()),
        Profile::Cicp(CICP_DISPLAY_P3) => Some(display_p3_icc()),
        Profile::Cicp([primaries, transfer, ..]) => {
            let (primaries, transfer) = code_points(*primaries, *transfer)?;
            let to_d50 = mul(&d65_to_d50()?, &rgb_to_xyz(primaries)?);
            let curve = match transfer {
                Transfer::Srgb => srgb_curve(),
                Transfer::Gamma(gamma) => gamma_curve(gamma),
            };
            Some(matrix_icc("RGB", &to_d50, curve))
        }
    }
}

/// One tag of a profile: its signature and data.
type Tag = (&'static [u8; 4], Vec<u8>);

fn xyz(v: [f64; 3]) -> Vec<u8> {
    let mut d = b"XYZ \0\0\0\0".to_vec();
    for c in v {
        d.extend_from_slice(&((c * 65_536.0).round() as i32).to_be_bytes());
    }
    d
}

fn text(s: &str) -> Vec<u8> {
    let mut d = b"mluc\0\0\0\0\0\0\0\x01\0\0\0\x0c".to_vec();
    let utf16: Vec<u8> = s.encode_utf16().flat_map(u16::to_be_bytes).collect();
    d.extend_from_slice(b"enUS");
    d.extend_from_slice(&(utf16.len() as u32).to_be_bytes());
    d.extend_from_slice(&28u32.to_be_bytes());
    d.extend_from_slice(&utf16);
    d
}

/// The sRGB curve as a parametric curve (type 3).
fn srgb_curve() -> Vec<u8> {
    let mut d = b"para\0\0\0\0".to_vec();
    d.extend_from_slice(&3u16.to_be_bytes());
    d.extend_from_slice(&[0, 0]);
    for v in [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045] {
        d.extend_from_slice(&((v * 65_536.0f64).round() as i32).to_be_bytes());
    }
    d
}

/// A power as a parametric curve (type 0).
fn gamma_curve(gamma: f32) -> Vec<u8> {
    let mut d = b"para\0\0\0\0\0\0\0\0".to_vec();
    d.extend_from_slice(&((gamma * 65_536.0).round() as i32).to_be_bytes());
    d
}

/// The Bradford adaptation from the D65 white of the space to the D50 of the profile connection
/// space, as the `sf32` array of the `chad` tag.
fn adaptation() -> Vec<u8> {
    let mut d = b"sf32\0\0\0\0".to_vec();
    for v in [
        1.047_88_f64,
        0.022_91,
        -0.050_22,
        0.029_58,
        0.990_48,
        -0.017_05,
        -0.009_25,
        0.015_07,
        0.751_65,
    ] {
        d.extend_from_slice(&((v * 65_536.0).round() as i32).to_be_bytes());
    }
    d
}

/// The profile of Display P3.
pub(in crate::image) fn display_p3_icc() -> Vec<u8> {
    let colorants = [
        [0.51512, 0.29198, 0.15710],
        [0.24120, 0.69225, 0.06657],
        [-0.00105, 0.04189, 0.78407],
    ];
    matrix_icc("Display P3", &colorants, srgb_curve())
}

/// A version 4 matrix profile of a few hundred bytes: the matrix from linear RGB to the XYZ of D50,
/// and the curve of the three colours.
fn matrix_icc(name: &str, to_d50: &Matrix, curve: Vec<u8>) -> Vec<u8> {
    let colorant = |i: usize| xyz(to_d50.map(|row| row[i]));
    let tags: Vec<Tag> = vec![
        (b"desc", text(name)),
        (b"cprt", text("No copyright")),
        (b"wtpt", xyz([0.96420, 1.0, 0.82491])),
        (b"chad", adaptation()),
        (b"rXYZ", colorant(0)),
        (b"gXYZ", colorant(1)),
        (b"bXYZ", colorant(2)),
        (b"rTRC", curve.clone()),
        (b"gTRC", curve.clone()),
        (b"bTRC", curve),
    ];
    let mut out = vec![0u8; 128];
    out[8..12].copy_from_slice(&[4, 0x30, 0, 0]);
    out[12..16].copy_from_slice(b"mntr");
    out[16..20].copy_from_slice(b"RGB ");
    out[20..24].copy_from_slice(b"XYZ ");
    // The date the profile is made: any fixed, valid one.
    out[24..36].copy_from_slice(&[0x07, 0xE8, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0]);
    out[36..40].copy_from_slice(b"acsp");
    // The D50 illuminant of the connection space.
    out[68..80].copy_from_slice(&[0, 0, 0xF6, 0xD6, 0, 1, 0, 0, 0, 0, 0xD3, 0x2D]);
    out.extend_from_slice(&(tags.len() as u32).to_be_bytes());
    let mut at = 132 + tags.len() * 12;
    let mut data = Vec::new();
    for (name, d) in &tags {
        // Every tag starts on a multiple of four.
        let mut d = d.clone();
        d.resize(d.len().div_ceil(4) * 4, 0);
        out.extend_from_slice(*name);
        out.extend_from_slice(&(at as u32).to_be_bytes());
        out.extend_from_slice(&(d.len() as u32).to_be_bytes());
        at += d.len();
        data.extend_from_slice(&d);
    }
    out.extend_from_slice(&data);
    let len = out.len() as u32;
    out[0..4].copy_from_slice(&len.to_be_bytes());
    out
}
