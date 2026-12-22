//! The colour convention of a [`Scene`](super::Scene), in one place.
//!
//! - `Material::base_color` and `Material::emissive` are linear `f32`.
//! - `Vertex::color` is sRGB-encoded `u8` like the textures it multiplies, with a linear alpha.
//!
//! OBJ `Kd` / `Ke` are sRGB in the file and become linear here; OBJ and PLY vertex colours are sRGB
//! bytes already and stay as they are; glTF `COLOR_0` is linear and becomes sRGB.

use std::sync::OnceLock;

/// sRGB-encoded value (0..1) to linear.
pub(crate) fn srgb_to_linear(c: f32) -> f32 {
    if c.is_nan() {
        return 0.0;
    }
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Steps of the linear to sRGB table: finer than one output level everywhere but near black, where
/// the curve is linear and the error stays below one level.
const LUT_SIZE: usize = 4096;

fn lut() -> &'static [u8; LUT_SIZE + 1] {
    static LUT: OnceLock<[u8; LUT_SIZE + 1]> = OnceLock::new();
    LUT.get_or_init(|| {
        std::array::from_fn(|i| {
            let l = i as f32 / LUT_SIZE as f32;
            let s = if l <= 0.003_130_8 {
                l * 12.92
            } else {
                1.055 * l.powf(1.0 / 2.4) - 0.055
            };
            (s * 255.0 + 0.5) as u8
        })
    })
}

/// Linear value (0..1, clamped; NaN is 0) to an sRGB-encoded byte.
#[inline]
pub(crate) fn linear_to_srgb_u8(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let c = if c.is_nan() { 0.0 } else { c };
    lut()[(c * LUT_SIZE as f32 + 0.5) as usize]
}

/// A linear alpha (0..1) as a byte.
#[inline]
pub(crate) fn alpha_u8(a: f32) -> u8 {
    let a = if a.is_nan() { 0.0 } else { a.clamp(0.0, 1.0) };
    (a * 255.0 + 0.5) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curves_are_inverse_and_hit_the_ends() {
        assert_eq!(linear_to_srgb_u8(0.0), 0);
        assert_eq!(linear_to_srgb_u8(1.0), 255);
        assert_eq!(linear_to_srgb_u8(f32::NAN), 0);
        assert_eq!(srgb_to_linear(f32::NAN), 0.0);
        assert_eq!(linear_to_srgb_u8(7.0), 255);
        assert!((srgb_to_linear(0.5) - 0.214_041).abs() < 1e-5);
        for byte in 0..=255u8 {
            let linear = srgb_to_linear(f32::from(byte) / 255.0);
            let back = i32::from(linear_to_srgb_u8(linear));
            assert!((back - i32::from(byte)).abs() <= 1, "{byte} -> {back}");
        }
    }

    #[test]
    fn mid_grey_linear_is_brighter_when_encoded() {
        assert_eq!(linear_to_srgb_u8(0.5), 188);
        assert_eq!(alpha_u8(0.5), 128);
    }
}
