//! Reads the colours of an ICC profile that is a matrix of primaries and curves. The bytes come from
//! a file nobody vouches for: every number is checked against the size, and anything that is not
//! understood is an error, never an approximation.

use super::colour::{ColorSpace, Transfer};
use crate::common::binary::bytes::{be16, be32};
use crate::error::CoreError;
use crate::image::matrix::{D50, Matrix, SRGB, apply, d65_to_d50, invert, mul, rgb_to_xyz, xyz_of};

/// Largest number of tags read from the table.
const MAX_TAGS: usize = 256;
/// Largest table-based curve (entries).
const MAX_CURVE_ENTRIES: usize = 65_536;
/// How far a tone curve may be from the sRGB curve or a pure power, in linear light.
const CURVE_TOLERANCE: f64 = 0.002;

/// Why a profile cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProfileError {
    #[error("the profile is cut short or its sizes do not fit")]
    Truncated,
    #[error("the data is not an ICC profile")]
    NotAProfile,
    #[error("the profile is not for RGB pictures")]
    NotRgb,
    #[error("the profile is table based, which the editor cannot follow")]
    TableBased,
    #[error("the profile has no colorants or tone curves of a matrix profile")]
    MissingTag,
    #[error("a tag of the profile is malformed")]
    BadTag,
    #[error("the tone curves of the profile are neither sRGB nor a power")]
    UnsupportedCurve,
}

impl From<ProfileError> for CoreError {
    fn from(error: ProfileError) -> Self {
        CoreError::Unsupported(error.to_string())
    }
}

/// A signed 15.16 fixed point number.
fn s15(b: &[u8], at: usize) -> Option<f64> {
    Some(f64::from(be32(b, at)? as i32) / 65_536.0)
}

/// The tag `name`: its data, or an error when it lies outside the profile.
fn tag<'a>(profile: &'a [u8], name: &[u8; 4]) -> Result<Option<&'a [u8]>, ProfileError> {
    let count = be32(profile, 128).ok_or(ProfileError::Truncated)? as usize;
    if count > MAX_TAGS || 132 + count * 12 > profile.len() {
        return Err(ProfileError::Truncated);
    }
    for i in 0..count {
        let entry = 132 + i * 12;
        if &profile[entry..entry + 4] != name {
            continue;
        }
        let start = be32(profile, entry + 4).ok_or(ProfileError::Truncated)? as usize;
        let len = be32(profile, entry + 8).ok_or(ProfileError::Truncated)? as usize;
        let end = start.checked_add(len).ok_or(ProfileError::Truncated)?;
        return profile
            .get(start..end)
            .map(Some)
            .ok_or(ProfileError::Truncated);
    }
    Ok(None)
}

/// A tone curve of a profile.
enum Curve {
    Power(f64),
    Table(Vec<f64>),
    /// Parametric function type 0..=4 with its parameters `g a b c d e f`.
    Parametric(u16, [f64; 7]),
}

impl Curve {
    fn read(data: &[u8]) -> Result<Self, ProfileError> {
        match data.get(..4).ok_or(ProfileError::BadTag)? {
            b"curv" => {
                let count = be32(data, 8).ok_or(ProfileError::BadTag)? as usize;
                match count {
                    0 => Ok(Curve::Power(1.0)),
                    1 => Ok(Curve::Power(
                        f64::from(be16(data, 12).ok_or(ProfileError::BadTag)?) / 256.0,
                    )),
                    n if n <= MAX_CURVE_ENTRIES => (0..n)
                        .map(|i| be16(data, 12 + i * 2).map(|v| f64::from(v) / 65_535.0))
                        .collect::<Option<Vec<_>>>()
                        .map(Curve::Table)
                        .ok_or(ProfileError::BadTag),
                    _ => Err(ProfileError::BadTag),
                }
            }
            b"para" => {
                let kind = be16(data, 8).ok_or(ProfileError::BadTag)?;
                let count = match kind {
                    0 => 1,
                    1 => 3,
                    2 => 4,
                    3 => 5,
                    4 => 7,
                    _ => return Err(ProfileError::BadTag),
                };
                let mut p = [0.0; 7];
                for (i, v) in p.iter_mut().take(count).enumerate() {
                    *v = s15(data, 12 + i * 4).ok_or(ProfileError::BadTag)?;
                }
                Ok(Curve::Parametric(kind, p))
            }
            _ => Err(ProfileError::BadTag),
        }
    }

    /// Linear light of the encoded value `x` in 0..=1.
    fn eval(&self, x: f64) -> f64 {
        match self {
            Curve::Power(g) => x.powf(*g),
            Curve::Table(t) => {
                let f = x * (t.len() - 1) as f64;
                let i = (f as usize).min(t.len() - 2);
                t[i] + (t[i + 1] - t[i]) * (f - i as f64)
            }
            Curve::Parametric(kind, p) => {
                let [g, a, b, c, d, e, f] = *p;
                let on = |x: f64| (a * x + b).max(0.0).powf(g);
                match kind {
                    0 => x.powf(g),
                    1 => {
                        if x >= -b / a {
                            on(x)
                        } else {
                            0.0
                        }
                    }
                    2 => {
                        if x >= -b / a {
                            on(x) + c
                        } else {
                            c
                        }
                    }
                    3 => {
                        if x >= d {
                            on(x)
                        } else {
                            c * x
                        }
                    }
                    _ => {
                        if x >= d {
                            on(x) + e
                        } else {
                            c * x + f
                        }
                    }
                }
            }
        }
    }

    /// The transfer curve this one is, or an error when it is neither sRGB nor a power.
    fn classify(&self) -> Result<Transfer, ProfileError> {
        let xs: Vec<f64> = (0..=32).map(|i| f64::from(i) / 32.0).collect();
        let worst = |reference: &dyn Fn(f64) -> f64| {
            xs.iter()
                .map(|&x| (self.eval(x) - reference(x)).abs())
                .fold(0.0, f64::max)
        };
        let srgb = |x: f64| f64::from(Transfer::Srgb.decode(x as f32));
        if worst(&srgb) <= CURVE_TOLERANCE {
            return Ok(Transfer::Srgb);
        }
        let middle = self.eval(0.5);
        if middle > 0.0 && middle < 1.0 {
            let g = middle.ln() / 0.5f64.ln();
            if worst(&|x: f64| x.powf(g)) <= CURVE_TOLERANCE {
                return Ok(Transfer::Gamma(g as f32));
            }
        }
        Err(ProfileError::UnsupportedCurve)
    }
}

/// The colour space of a matrix profile.
pub(super) fn parse(profile: &[u8]) -> Result<ColorSpace, ProfileError> {
    let size = be32(profile, 0).ok_or(ProfileError::Truncated)? as usize;
    if profile.len() < 132 || size < 132 || size > profile.len() {
        return Err(ProfileError::Truncated);
    }
    let profile = &profile[..size];
    if profile.get(36..40) != Some(b"acsp") {
        return Err(ProfileError::NotAProfile);
    }
    if profile.get(16..20) != Some(b"RGB ") {
        return Err(ProfileError::NotRgb);
    }
    let colorants = colorants(profile)?;
    let transfer = transfer(profile)?;
    // Colorants are in D50 XYZ: to linear sRGB through the D50 form of sRGB.
    let srgb_d50 = rgb_to_xyz(&SRGB)
        .zip(d65_to_d50())
        .map(|(srgb, adapt)| mul(&adapt, &srgb))
        .and_then(|m| invert(&m))
        .ok_or(ProfileError::BadTag)?;
    ColorSpace::from_matrix(&mul(&srgb_d50, &colorants), transfer).ok_or(ProfileError::BadTag)
}

/// Whether the profile is a whole one for RGB pictures, which a program that knows tables and any
/// curve can use, whether [`parse`] does or not.
pub(crate) fn is_sound(profile: &[u8]) -> bool {
    let whole = || {
        let size = be32(profile, 0)? as usize;
        let profile = profile.get(..size)?;
        if profile.get(36..40)? != b"acsp" || profile.get(16..20)? != b"RGB " {
            return None;
        }
        let has = |name| tag(profile, name).ok().map(|found| found.is_some());
        if has(b"A2B0")? || has(b"A2B1")? {
            return Some(());
        }
        for name in [b"rXYZ", b"gXYZ", b"bXYZ"] {
            let data = tag(profile, name).ok()??;
            (data.starts_with(b"XYZ ") && data.len() >= 20).then_some(())?;
        }
        for name in [b"rTRC", b"gTRC", b"bTRC"] {
            Curve::read(tag(profile, name).ok()??).ok()?;
        }
        Some(())
    };
    whole().is_some()
}

/// The sRGB level of each of the `levels` levels of the pictures of a grey profile; `None` for a
/// profile of another kind.
pub(crate) fn grey_levels(profile: &[u8], levels: usize) -> Option<Result<Vec<u16>, ProfileError>> {
    if profile.get(36..40) != Some(b"acsp") || profile.get(16..20) != Some(b"GRAY") {
        return None;
    }
    let curve = || {
        let size = be32(profile, 0).ok_or(ProfileError::Truncated)? as usize;
        if size < 132 || size > profile.len() {
            return Err(ProfileError::Truncated);
        }
        let data = tag(&profile[..size], b"kTRC")?.ok_or(ProfileError::MissingTag)?;
        Curve::read(data)
    };
    Some(curve().map(|curve| {
        let top = (levels - 1) as f64;
        (0..levels)
            .map(|i| {
                let light = curve.eval(i as f64 / top).clamp(0.0, 1.0) as f32;
                (f64::from(Transfer::Srgb.encode(light)) * top).round() as u16
            })
            .collect()
    }))
}

/// The columns of the matrix from linear RGB to XYZ (D50).
fn colorants(profile: &[u8]) -> Result<Matrix, ProfileError> {
    let mut columns = [[0.0; 3]; 3];
    for (column, name) in columns.iter_mut().zip([b"rXYZ", b"gXYZ", b"bXYZ"]) {
        let Some(data) = tag(profile, name)? else {
            let tables = [b"A2B0", b"A2B1"]
                .iter()
                .any(|t| matches!(tag(profile, t), Ok(Some(_))));
            return Err(if tables {
                ProfileError::TableBased
            } else {
                ProfileError::MissingTag
            });
        };
        if data.get(..4) != Some(b"XYZ ") {
            return Err(ProfileError::BadTag);
        }
        for (i, v) in column.iter_mut().enumerate() {
            *v = s15(data, 8 + i * 4).ok_or(ProfileError::BadTag)?;
        }
    }
    let m: Matrix = std::array::from_fn(|i| std::array::from_fn(|j| columns[j][i]));
    // The colorants of a real profile add up to the white of the connection space.
    let white = apply(&m, [1.0; 3]);
    let d50 = xyz_of(D50);
    if (0..3).any(|i| (white[i] - d50[i]).abs() >= 0.05) || invert(&m).is_none() {
        return Err(ProfileError::BadTag);
    }
    Ok(m)
}

/// The one transfer curve of the three channels.
fn transfer(profile: &[u8]) -> Result<Transfer, ProfileError> {
    let mut found: Vec<Transfer> = Vec::with_capacity(3);
    for name in [b"rTRC", b"gTRC", b"bTRC"] {
        let data = tag(profile, name)?.ok_or(ProfileError::MissingTag)?;
        found.push(Curve::read(data)?.classify()?);
    }
    let same = found.windows(2).all(|w| match (w[0], w[1]) {
        (Transfer::Srgb, Transfer::Srgb) => true,
        (Transfer::Gamma(a), Transfer::Gamma(b)) => (a - b).abs() < 0.02,
        _ => false,
    });
    if same {
        Ok(found[0])
    } else {
        Err(ProfileError::UnsupportedCurve)
    }
}
