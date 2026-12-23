//! Bump maps: OBJ materials name a height map, or (as Blender writes them) a normal map, under the
//! same `map_bump`. The renderers only know normal maps, so a grey image is converted when it is
//! decoded, on the thread that decodes it.

use rayon::prelude::*;

use super::DecodedTexture;
use crate::model3d::Wrap;

/// How steep a full-strength bump map of 1024 pixels reads. A bigger image of the same picture
/// has smaller steps from pixel to pixel, so the slope is scaled by the size.
const GAIN: f32 = 3.0;
/// Channels of a grey pixel differ by at most this much.
const GREY_TOLERANCE: u8 = 4;
/// The rows of a conversion that one thread takes at a time.
const ROWS_PER_JOB: usize = 16;

/// True when no pixel has colour: the image is a height map.
fn is_grey(texture: &DecodedTexture) -> bool {
    texture.rgba.par_chunks(1 << 16).all(|chunk| {
        chunk.as_chunks::<4>().0.iter().all(|p| {
            let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
            hi - lo <= GREY_TOLERANCE
        })
    })
}

/// The texture as a normal map (+Y up, green up the image, the glTF orientation): a grey image is a
/// height map whose slope, a Sobel filter over the 3 x 3 texels around each one, tilts the normal
/// away from the high side (white is high) by `strength`; edges wrap as `wrap` says. A coloured
/// image is a normal map already and comes back as it is.
pub(super) fn to_normal_map(
    texture: DecodedTexture,
    strength: f32,
    wrap: (Wrap, Wrap),
) -> DecodedTexture {
    let (w, h) = (texture.width as usize, texture.height as usize);
    if w == 0 || h == 0 || texture.rgba.len() != w * h * 4 || !is_grey(&texture) {
        return texture;
    }
    let height = |x: i64, y: i64| -> f32 {
        let at = (wrap.1.index(y, h as u32) * w + wrap.0.index(x, w as u32)) * 4;
        let p = &texture.rgba[at..at + 3];
        (f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2])) / (3.0 * 255.0)
    };
    let gain =
        if strength.is_finite() { strength } else { 1.0 } * GAIN * (w.max(h) as f32 / 1024.0);
    let mut rgba = vec![0u8; w * h * 4];
    rgba.par_chunks_mut(w * 4 * ROWS_PER_JOB)
        .enumerate()
        .for_each(|(job, rows)| {
            for (r, row) in rows.chunks_exact_mut(w * 4).enumerate() {
                let y = (job * ROWS_PER_JOB + r) as i64;
                for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let x = x as i64;
                    let [tl, t, tr] =
                        [height(x - 1, y - 1), height(x, y - 1), height(x + 1, y - 1)];
                    let [l, r] = [height(x - 1, y), height(x + 1, y)];
                    let [bl, b, br] =
                        [height(x - 1, y + 1), height(x, y + 1), height(x + 1, y + 1)];
                    // Height change per texel to the right and down the image.
                    let dx = ((tr + 2.0 * r + br) - (tl + 2.0 * l + bl)) / 8.0;
                    let dy = ((bl + 2.0 * b + br) - (tl + 2.0 * t + tr)) / 8.0;
                    // The normal leans away from rising ground; "up" in the image is up the rows.
                    let n = [-dx * gain, dy * gain, 1.0];
                    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                    for k in 0..3 {
                        out[k] = ((n[k] / len * 0.5 + 0.5) * 255.0).round() as u8;
                    }
                    out[3] = 255;
                }
            }
        });
    DecodedTexture {
        width: texture.width,
        height: texture.height,
        rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAMP: (Wrap, Wrap) = (Wrap::Clamp, Wrap::Clamp);

    fn grey(width: u32, height: u32, value: impl Fn(u32, u32) -> u8) -> DecodedTexture {
        let mut rgba = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let v = value(x, y);
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        DecodedTexture {
            width,
            height,
            rgba,
        }
    }

    fn pixel(t: &DecodedTexture, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * t.width + x) * 4) as usize;
        t.rgba[at..at + 4].try_into().unwrap()
    }

    /// A step up to the right at the middle of a 1024 pixel wide image (the size the gain is for).
    fn step_right() -> DecodedTexture {
        grey(1024, 4, |x, _| if x < 512 { 0 } else { 255 })
    }

    #[test]
    fn ground_rising_to_the_right_leans_the_normal_left() {
        let normal = to_normal_map(step_right(), 1.0, CLAMP);
        let p = pixel(&normal, 511, 2);
        assert!(p[0] < 60, "red is x, far below 128 leans left: {p:?}");
        assert!((i32::from(p[1]) - 128).abs() <= 1, "no slope in y: {p:?}");
        assert!(p[2] > 128, "still facing out: {p:?}");
        // Far from the edge the ground is flat.
        assert_eq!(pixel(&normal, 100, 2), [128, 128, 255, 255]);
    }

    #[test]
    fn ground_rising_down_the_image_leans_the_normal_up_the_image() {
        let rising_down = grey(4, 1024, |_, y| if y < 512 { 0 } else { 255 });
        let normal = to_normal_map(rising_down, 1.0, CLAMP);
        let p = pixel(&normal, 2, 511);
        // Green up is up the image, towards the lower rows' side of the step: rising down means
        // the normal tilts up the image, green high.
        assert!(p[1] > 200, "{p:?}");
        assert!((i32::from(p[0]) - 128).abs() <= 1, "{p:?}");
    }

    #[test]
    fn a_flat_image_is_a_flat_map_and_a_negative_strength_flips_the_lean() {
        let flat = to_normal_map(grey(8, 8, |_, _| 90), 1.0, (Wrap::Repeat, Wrap::Repeat));
        assert_eq!(pixel(&flat, 3, 3), [128, 128, 255, 255]);
        let a = to_normal_map(step_right(), 1.0, CLAMP);
        let b = to_normal_map(step_right(), -1.0, CLAMP);
        assert!(pixel(&a, 511, 2)[0] < 128 && pixel(&b, 511, 2)[0] > 128);
        // Strength 0 leaves the surface flat.
        let none = to_normal_map(step_right(), 0.0, CLAMP);
        assert_eq!(pixel(&none, 511, 2), [128, 128, 255, 255]);
    }

    #[test]
    fn the_edge_follows_the_wrap_mode() {
        // Only the last column is white.
        let last = || grey(1024, 4, |x, _| if x == 1023 { 255 } else { 0 });
        // Repeat sees the white column across the left edge: the ground falls towards the right
        // there, so the normal leans right. Clamp sees a flat edge.
        let repeat = to_normal_map(last(), 1.0, (Wrap::Repeat, Wrap::Repeat));
        let clamp = to_normal_map(last(), 1.0, CLAMP);
        assert!(pixel(&repeat, 0, 2)[0] > 200);
        assert_eq!(pixel(&clamp, 0, 2)[0], 128);
    }

    #[test]
    fn a_coloured_image_is_kept_as_the_normal_map_it_is() {
        let normal_map = DecodedTexture {
            width: 2,
            height: 2,
            rgba: [[128, 128, 255, 255], [200, 100, 220, 255]]
                .concat()
                .repeat(2),
        };
        assert_eq!(
            to_normal_map(normal_map.clone(), 1.0, (Wrap::Repeat, Wrap::Repeat)),
            normal_map
        );
    }
}
