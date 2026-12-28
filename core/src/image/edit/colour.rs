//! The colour space of a file: its primaries as a matrix to and from linear sRGB, and its transfer curve.

use super::icc::{self, ProfileError};
use crate::image::matrix::{
    ADOBE_RGB, DISPLAY_P3, Matrix, Primaries, SRGB, invert, mul, narrow, rgb_to_xyz,
};

/// The curve between the numbers in a file and linear light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Transfer {
    Srgb,
    /// A pure power: `light = value ^ gamma`.
    Gamma(f32),
}

impl Transfer {
    /// Linear light of an encoded value.
    pub fn decode(self, v: f32) -> f32 {
        match self {
            Transfer::Srgb => {
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            }
            Transfer::Gamma(g) => v.max(0.0).powf(g),
        }
    }

    /// The linear light of every value a file holds, from 0 to `most`.
    pub(crate) fn decode_table(self, most: u16) -> Vec<f32> {
        (0..=most)
            .map(|v| self.decode(f32::from(v) / f32::from(most)))
            .collect()
    }

    /// The encoded value of linear light.
    pub fn encode(self, v: f32) -> f32 {
        let v = v.max(0.0);
        match self {
            Transfer::Srgb => {
                if v <= 0.003_130_8 {
                    v * 12.92
                } else {
                    1.055 * v.powf(1.0 / 2.4) - 0.055
                }
            }
            Transfer::Gamma(g) => v.powf(1.0 / g),
        }
    }

    /// The value the preview shader gets: the exponent, or 0 for the sRGB curve.
    pub(super) fn gamma_uniform(self) -> f32 {
        match self {
            Transfer::Srgb => 0.0,
            Transfer::Gamma(g) => g,
        }
    }
}

/// Primaries and transfer curve of a picture's colours.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorSpace {
    to_srgb: [[f32; 3]; 3],
    from_srgb: [[f32; 3]; 3],
    transfer: Transfer,
}

impl ColorSpace {
    pub fn srgb() -> Self {
        Self::from_primaries(&SRGB, Transfer::Srgb)
    }

    pub fn display_p3() -> Self {
        Self::from_primaries(&DISPLAY_P3, Transfer::Srgb)
    }

    pub fn adobe_rgb() -> Self {
        Self::from_primaries(&ADOBE_RGB, Transfer::Gamma(2.199_218_8))
    }

    /// The space of an ICC profile (matrix and curves only; tables are an error).
    pub fn from_icc(profile: &[u8]) -> Result<Self, ProfileError> {
        icc::parse(profile)
    }

    pub(in crate::image) fn from_primaries(primaries: &Primaries, transfer: Transfer) -> Self {
        // The standards' own numbers can always be inverted.
        let srgb = rgb_to_xyz(&SRGB).and_then(|m| invert(&m));
        let own = rgb_to_xyz(primaries);
        match (srgb, own) {
            (Some(inverse), Some(own)) => Self::from_matrix(&mul(&inverse, &own), transfer)
                .unwrap_or_else(|| Self::identity(transfer)),
            _ => Self::identity(transfer),
        }
    }

    /// From the matrix that takes linear RGB of the space to linear sRGB.
    pub(super) fn from_matrix(to_srgb: &Matrix, transfer: Transfer) -> Option<Self> {
        Some(Self {
            to_srgb: narrow(to_srgb),
            from_srgb: narrow(&invert(to_srgb)?),
            transfer,
        })
    }

    fn identity(transfer: Transfer) -> Self {
        let one = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        Self {
            to_srgb: one,
            from_srgb: one,
            transfer,
        }
    }

    /// The matrix from linear light of this space to linear sRGB (rows are output channels).
    pub fn to_srgb(&self) -> [[f32; 3]; 3] {
        self.to_srgb
    }

    /// The matrix from linear sRGB to linear light of this space.
    pub fn from_srgb(&self) -> [[f32; 3]; 3] {
        self.from_srgb
    }

    pub fn transfer(&self) -> Transfer {
        self.transfer
    }
}
