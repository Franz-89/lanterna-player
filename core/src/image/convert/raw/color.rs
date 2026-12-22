//! The colours of a developed camera file: from what the sensor saw to sRGB.
//!
//! rawler can do this step, but it takes a colour that does not fit in sRGB towards grey, so bright
//! saturated things come out pale. Here each channel is cut where it ends, as cameras do.

use rawler::RawImage;
use rawler::imgop::chromatic_adaption::adapt_bradford;
use rawler::imgop::develop::Intermediate;
use rawler::imgop::matrix::{multiply, normalize, pseudo_inverse, transform_1d};
use rawler::imgop::srgb::srgb_apply_gamma;
use rawler::imgop::xyz::{Illuminant, SRGB_TO_XYZ_D65};
use rayon::prelude::*;

use crate::error::{CoreError, Result};

/// The light the colour matrices of a file are for, best first.
const ILLUMINANTS: [Illuminant; 9] = [
    Illuminant::D65,
    Illuminant::A,
    Illuminant::B,
    Illuminant::C,
    Illuminant::D50,
    Illuminant::D55,
    Illuminant::D75,
    Illuminant::Daylight,
    Illuminant::Flash,
];

/// The 16 bit sRGB pixels of `developed`, the picture of `raw` in the colours of its sensor
/// (linear, `0..=1`).
pub(super) fn to_srgb(raw: &RawImage, developed: &Intermediate) -> Result<Vec<u16>> {
    match developed {
        Intermediate::Monochrome(p) => {
            let mut out = vec![0u16; p.data.len() * 3];
            out.par_chunks_exact_mut(3)
                .zip(p.data.par_iter())
                .for_each(|(px, &v)| px.fill(display(v)));
            Ok(out)
        }
        Intermediate::ThreeColor(p) => Ok(converted(&p.data, &Balance::<3>::of(raw)?)),
        Intermediate::FourColor(p) => Ok(converted(&p.data, &Balance::<4>::of(raw)?)),
    }
}

fn converted<const N: usize>(pixels: &[[f32; N]], balance: &Balance<N>) -> Vec<u16> {
    let mut out = vec![0u16; pixels.len() * 3];
    out.par_chunks_exact_mut(3)
        .zip(pixels.par_iter())
        .for_each(|(dst, px)| dst.copy_from_slice(&balance.srgb(px).map(display)));
    out
}

/// The 16 bit sRGB value of the linear `v`.
fn display(v: f32) -> u16 {
    (srgb_apply_gamma(v.clamp(0.0, 1.0)) * 65_535.0).round() as u16
}

/// How the `N` colours of a sensor become the three of sRGB.
struct Balance<const N: usize> {
    /// White balance; the smallest is 1, so what is clipped on the sensor stays white.
    gains: [f32; N],
    /// Balanced sensor colours to linear sRGB.
    matrix: [[f32; N]; 3],
}

impl<const N: usize> Balance<N> {
    fn of(raw: &RawImage) -> Result<Self> {
        let xyz_to_camera = match raw.color_matrix_find_first(ILLUMINANTS) {
            None => None,
            Some((Illuminant::D65, flat)) => transform_1d::<N, 3>(&flat),
            // Only a matrix of three colours can be adapted to another light.
            Some((light, flat)) if N == 3 => transform_1d::<3, 3>(&flat)
                .map(|m| adapt_bradford(&light, &Illuminant::D65, &m))
                .and_then(|m| transform_1d::<N, 3>(m.as_flattened())),
            Some((_, flat)) => transform_1d::<N, 3>(&flat),
        }
        .ok_or_else(|| CoreError::Unsupported("camera file with unknown colours".into()))?;
        Ok(Self::new(raw.wb_coeffs, &xyz_to_camera))
    }

    fn new(coefficients: [f32; 4], xyz_to_camera: &[[f32; 3]; N]) -> Self {
        // A coefficient that is missing is the green one's.
        let mut gains: [f32; N] = std::array::from_fn(|i| {
            [coefficients[i], coefficients[1]]
                .into_iter()
                .find(|g| g.is_finite() && *g > 0.0)
                .unwrap_or(1.0)
        });
        let least = gains.iter().copied().fold(f32::INFINITY, f32::min);
        gains = gains.map(|g| g / least);
        let matrix = pseudo_inverse(normalize(multiply(xyz_to_camera, &SRGB_TO_XYZ_D65)));
        Self { gains, matrix }
    }

    /// Linear sRGB of a pixel; values outside `0..=1` do not fit in sRGB.
    fn srgb(&self, px: &[f32; N]) -> [f32; 3] {
        let balanced: [f32; N] = std::array::from_fn(|i| (px[i] * self.gains[i]).min(1.0));
        self.matrix
            .map(|row| row.iter().zip(&balanced).map(|(m, v)| m * v).sum())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The daylight matrix of a real camera, whose blue is far more saturated than sRGB's.
    const CAMERA: [[f32; 3]; 3] = [
        [0.9437, -0.2812, -0.0774],
        [-0.8405, 1.6215, 0.2291],
        [-0.0709, 0.0596, 0.7181],
    ];

    #[test]
    fn grey_and_clipped_white_stay_neutral() {
        let balance = Balance::<3>::new([1.6, 1.0, 2.2, f32::NAN], &CAMERA);
        let grey = balance.srgb(&[0.25 / 1.6, 0.25, 0.25 / 2.2]);
        assert!(grey.iter().all(|v| (v - 0.25).abs() < 1e-3), "{grey:?}");
        let white = balance.srgb(&[1.0, 1.0, 1.0]);
        assert!(white.iter().all(|v| (v - 1.0).abs() < 1e-3), "{white:?}");
        // The smallest gain is 1, also when the file's is below it.
        let warm = Balance::<3>::new([0.8, 1.0, 2.2, f32::NAN], &CAMERA);
        let white = warm.srgb(&[1.0, 1.0, 1.0]);
        assert!(white.iter().all(|v| (v - 1.0).abs() < 1e-3), "{white:?}");
    }

    #[test]
    fn a_bright_blue_stays_blue() {
        let balance = Balance::<3>::new([1.566, 1.0, 2.242, f32::NAN], &CAMERA);
        let [r, g, b] = balance.srgb(&[0.066, 0.266, 0.476]).map(display);
        assert_eq!(b, u16::MAX);
        assert!(r < 5_000 && g < 40_000, "{r} {g}");
    }

    #[test]
    fn missing_gains_are_the_green_one() {
        let balance = Balance::<3>::new([f32::NAN; 4], &CAMERA);
        assert_eq!(balance.gains, [1.0; 3]);
        let balance = Balance::<4>::new([2.0, 1.0, 1.5, f32::NAN], &[[0.3, 0.4, 0.3]; 4]);
        assert_eq!(balance.gains, [2.0, 1.0, 1.5, 1.0]);
    }
}
