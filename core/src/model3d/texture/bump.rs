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
const GREY_TOLERANCE: i32 = 4;
/// A normal map is blue: its mean blue is above its mean red and green by at least this much.
const BLUE_MARGIN: u64 = 24;
/// The rows of a conversion that one thread takes at a time.
const ROWS_PER_JOB: usize = 16;

/// What the pixels of an image add up to, to tell a height map from a normal map.
#[derive(Default, Clone, Copy)]
struct Census {
    /// Pixels that are not fully transparent.
    seen: u64,
    /// Of those, the ones with colour.
    coloured: u64,
    sum: [u64; 3],
}

impl Census {
    fn add(mut self, p: &[u8]) -> Self {
        if p[3] == 0 {
            return self;
        }
        self.seen += 1;
        let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
        self.coloured += u64::from(i32::from(hi) - i32::from(lo) > GREY_TOLERANCE);
        for k in 0..3 {
            self.sum[k] += u64::from(p[k]);
        }
        self
    }

    fn merge(mut self, other: Self) -> Self {
        self.seen += other.seen;
        self.coloured += other.coloured;
        for k in 0..3 {
            self.sum[k] += other.sum[k];
        }
        self
    }

    /// A normal map is mostly coloured pixels and, on average, bluer than it is red or green (a flat
    /// one is all (128, 128, 255)). Anything else, a grey picture with a few tinted pixels or a
    /// tinted height map (sepia is red, not blue), is a height map. An image with nothing visible
    /// is left as it is.
    fn is_normal_map(&self) -> bool {
        let n = self.seen.max(1);
        let [r, g, b] = self.sum.map(|s| s / n);
        self.coloured * 2 > self.seen && b > r + BLUE_MARGIN && b > g + BLUE_MARGIN
    }
}

fn census(texture: &DecodedTexture) -> Census {
    texture
        .rgba
        .par_chunks(1 << 16)
        .map(|chunk| {
            chunk
                .as_chunks::<4>()
                .0
                .iter()
                .fold(Census::default(), |c, p| c.add(p))
        })
        .reduce(Census::default, Census::merge)
}

/// The heights of row `y` (wrapped as `wrap` says), padded by one texel on each side with the
/// wrapped neighbours: `padded[x + 1]` is the height of column `x`.
fn height_row(texture: &DecodedTexture, y: i64, wrap: (Wrap, Wrap), padded: &mut Vec<f32>) {
    let (w, h) = (texture.width as usize, texture.height as usize);
    let row = wrap.1.index(y, h as u32) * w * 4;
    let height = |x: usize| {
        let p = &texture.rgba[row + x * 4..row + x * 4 + 3];
        (f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2])) / (3.0 * 255.0)
    };
    padded.clear();
    padded.push(height(wrap.0.index(-1, w as u32)));
    padded.extend((0..w).map(height));
    padded.push(height(wrap.0.index(w as i64, w as u32)));
}

/// The texture as a normal map (+Y up, green up the image, the glTF orientation): a grey image is a
/// height map whose slope, a Sobel filter over the 3 x 3 texels around each one, tilts the normal
/// away from the high side (white is high) by `strength`; edges wrap as `wrap` says. An image that
/// is a normal map already (see [`Census::is_normal_map`]) comes back as it is.
pub(super) fn to_normal_map(
    texture: DecodedTexture,
    strength: f32,
    wrap: (Wrap, Wrap),
) -> DecodedTexture {
    let (w, h) = (texture.width as usize, texture.height as usize);
    if w == 0 || h == 0 || texture.rgba.len() != w * h * 4 {
        return texture;
    }
    let census = census(&texture);
    if census.seen == 0 || census.is_normal_map() {
        return texture;
    }
    let gain =
        if strength.is_finite() { strength } else { 1.0 } * GAIN * (w.max(h) as f32 / 1024.0);
    let mut rgba = vec![0u8; w * h * 4];
    rgba.par_chunks_mut(w * 4 * ROWS_PER_JOB)
        .enumerate()
        .for_each(|(job, rows)| {
            // Three padded rows slide down the job: each height row is worked out once and the
            // texels in between need no wrapping.
            let first = (job * ROWS_PER_JOB) as i64;
            let (mut above, mut here, mut below) = (Vec::new(), Vec::new(), Vec::new());
            height_row(&texture, first - 1, wrap, &mut above);
            height_row(&texture, first, wrap, &mut here);
            for (r, row) in rows.chunks_exact_mut(w * 4).enumerate() {
                height_row(&texture, first + r as i64 + 1, wrap, &mut below);
                for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let (t, m, b) = (&above[x..x + 3], &here[x..x + 3], &below[x..x + 3]);
                    // Height change per texel to the right and down the image.
                    let dx = ((t[2] + 2.0 * m[2] + b[2]) - (t[0] + 2.0 * m[0] + b[0])) / 8.0;
                    let dy = ((b[0] + 2.0 * b[1] + b[2]) - (t[0] + 2.0 * t[1] + t[2])) / 8.0;
                    // The normal leans away from rising ground; "up" in the image is up the rows.
                    let n = [-dx * gain, dy * gain, 1.0];
                    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                    for k in 0..3 {
                        out[k] = ((n[k] / len * 0.5 + 0.5) * 255.0).round() as u8;
                    }
                    out[3] = 255;
                }
                std::mem::swap(&mut above, &mut here);
                std::mem::swap(&mut here, &mut below);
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

    #[test]
    #[ignore = "a measurement; run in release"]
    fn time_a_4096_square_height_map() {
        let image = || {
            let mut rgba = Vec::with_capacity(4096 * 4096 * 4);
            for i in 0..4096u32 * 4096 {
                let v = ((i % 4096) ^ (i / 4096)) as u8;
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
            DecodedTexture {
                width: 4096,
                height: 4096,
                rgba,
            }
        };
        let best = (0..5)
            .map(|_| {
                let texture = image();
                let t = std::time::Instant::now();
                std::hint::black_box(to_normal_map(texture, 1.0, (Wrap::Repeat, Wrap::Repeat)));
                t.elapsed()
            })
            .min()
            .unwrap();
        eprintln!("bump 4096x4096: best of 5 {best:?}");
    }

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

    fn lean(mut image: DecodedTexture, at: (u32, u32), pixel: [u8; 4]) -> DecodedTexture {
        let i = ((at.1 * image.width + at.0) * 4) as usize;
        image.rgba[i..i + 4].copy_from_slice(&pixel);
        image
    }

    #[test]
    fn one_tinted_pixel_does_not_turn_a_height_map_into_a_normal_map() {
        let tinted = lean(step_right(), (3, 1), [250, 10, 10, 255]);
        let converted = to_normal_map(tinted, 1.0, CLAMP);
        assert!(pixel(&converted, 511, 2)[0] < 60, "still converted");
        assert_eq!(pixel(&converted, 100, 2), [128, 128, 255, 255]);
    }

    #[test]
    fn a_height_map_with_a_tint_is_still_one_and_transparent_pixels_do_not_count() {
        // Sepia: every pixel coloured, but red above blue.
        let sepia = |v: u8| {
            [
                v,
                (f32::from(v) * 0.85) as u8,
                (f32::from(v) * 0.6) as u8,
                255,
            ]
        };
        let mut image = grey(1024, 4, |_, _| 0);
        for y in 0..4 {
            for x in 0..1024 {
                let v = if x < 512 { 40 } else { 250 };
                image = lean(image, (x, y), sepia(v));
            }
        }
        assert!(pixel(&to_normal_map(image, 1.0, CLAMP), 511, 2)[0] < 60);
        // A normal map with a transparent grey border stays a normal map.
        let mut normal = grey(8, 8, |_, _| 0);
        for y in 0..8 {
            for x in 0..8 {
                let pixel = if x < 4 {
                    [128, 128, 255, 255]
                } else {
                    [90, 90, 90, 0]
                };
                normal = lean(normal, (x, y), pixel);
            }
        }
        assert_eq!(to_normal_map(normal.clone(), 1.0, CLAMP), normal);
    }

    #[test]
    fn a_mostly_flat_normal_map_stays_a_normal_map() {
        let mut flat = DecodedTexture {
            width: 16,
            height: 16,
            rgba: [128, 128, 255, 255].repeat(256),
        };
        flat = lean(flat, (2, 2), [90, 160, 240, 255]);
        assert_eq!(to_normal_map(flat.clone(), 1.0, CLAMP), flat);
    }

    #[test]
    fn the_conversion_of_the_inside_equals_the_direct_formula() {
        // Every texel of a noisy image against the nine-neighbour formula, wrapping included.
        let image = grey(23, 17, |x, y| ((x * 37 + y * 91 + x * y * 13) % 251) as u8);
        let converted = to_normal_map(image.clone(), 0.7, (Wrap::Repeat, Wrap::Mirror));
        let gain = 0.7 * GAIN * (23.0 / 1024.0);
        let height = |x: i64, y: i64| {
            let at = (Wrap::Mirror.index(y, 17) * 23 + Wrap::Repeat.index(x, 23)) * 4;
            f32::from(image.rgba[at]) / 255.0
        };
        for y in 0..17i64 {
            for x in 0..23i64 {
                let dx = ((height(x + 1, y - 1) + 2.0 * height(x + 1, y) + height(x + 1, y + 1))
                    - (height(x - 1, y - 1) + 2.0 * height(x - 1, y) + height(x - 1, y + 1)))
                    / 8.0;
                let dy = ((height(x - 1, y + 1) + 2.0 * height(x, y + 1) + height(x + 1, y + 1))
                    - (height(x - 1, y - 1) + 2.0 * height(x, y - 1) + height(x + 1, y - 1)))
                    / 8.0;
                let n = [-dx * gain, dy * gain, 1.0];
                let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                let got = pixel(&converted, x as u32, y as u32);
                for k in 0..3 {
                    let want = ((n[k] / len * 0.5 + 0.5) * 255.0).round() as i32;
                    assert!((i32::from(got[k]) - want).abs() <= 1, "({x},{y}) {k}");
                }
            }
        }
    }
}
