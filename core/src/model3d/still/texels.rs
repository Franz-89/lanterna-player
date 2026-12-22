//! The textures a still picture needs: only the base colour textures of the materials that are
//! drawn, decoded one budget at a time and reduced at once, so a thumbnail never holds a 4K texture.

use std::sync::OnceLock;

use super::super::color::srgb_to_linear;
use super::super::plan::Run;
use super::super::texture::decode_reduced;
use super::super::{DecodedTexture, Scene, Wrap};

/// The longest side a texture keeps. A still is a few hundred pixels across, so more would only
/// be minified again.
pub(super) const MAX_SIDE: u32 = 512;

/// Textures a still decodes. A scene with more (a city of materials) draws the rest in their base
/// colour: every decode costs time, and a thumbnail must end soon.
const MAX_TEXTURES: usize = 256;
/// Texels kept by all the reduced textures together (4 bytes each): a scene with many textures gets
/// smaller ones, so the memory is the same whatever the count.
const MAX_KEPT_TEXELS: usize = 64 * MAX_SIDE as usize * MAX_SIDE as usize;

/// The longest side the textures keep when `count` of them are kept.
pub(super) fn side_for(count: usize) -> u32 {
    let share = MAX_KEPT_TEXELS / count.max(1);
    (share.isqrt() as u32).clamp(8, MAX_SIDE)
}

/// A reduced texture: RGBA bytes (sRGB colour, linear alpha), rows top to bottom.
pub(super) struct Texels {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// The reduced base colour texture of every texture index of the scene that a drawn run uses
/// (`None` for the rest and for a texture that cannot be read).
pub(super) fn load<'a>(scene: &Scene, runs: impl Iterator<Item = &'a Run>) -> Vec<Option<Texels>> {
    let mut wanted = vec![false; scene.textures.len()];
    for run in runs {
        let Some(material) = scene.materials.get(run.slot as usize) else {
            continue;
        };
        if let Some(t) = material.base_color_texture
            && let Some(flag) = wanted.get_mut(t.texture as usize)
        {
            *flag = true;
        }
    }
    let indices: Vec<usize> = (0..wanted.len())
        .filter(|&i| wanted[i])
        .take(MAX_TEXTURES)
        .collect();
    let sources: Vec<_> = indices.iter().map(|&i| &scene.textures[i].source).collect();
    let side = side_for(indices.len());
    let decoded = decode_reduced(&sources, |texture| reduce(texture, side));
    let mut out: Vec<Option<Texels>> = (0..wanted.len()).map(|_| None).collect();
    for (i, result) in indices.into_iter().zip(decoded) {
        out[i] = result.ok().flatten();
    }
    out
}

/// The texture box-averaged down to at most `max_side` a side (blocks of whole texels; an edge
/// block averages what it has). `None` for pixels that do not match the size.
fn reduce(texture: DecodedTexture, max_side: u32) -> Option<Texels> {
    let (w, h) = (texture.width as usize, texture.height as usize);
    if w == 0 || h == 0 || texture.rgba.len() != w * h * 4 {
        return None;
    }
    let factor = w.max(h).div_ceil(max_side as usize).max(1);
    if factor == 1 {
        return Some(Texels {
            width: texture.width,
            height: texture.height,
            rgba: texture.rgba,
        });
    }
    let (ow, oh) = (w.div_ceil(factor), h.div_ceil(factor));
    let mut out = vec![0u8; ow * oh * 4];
    for oy in 0..oh {
        let rows = oy * factor..((oy + 1) * factor).min(h);
        let mut sums = vec![0u32; ow * 4];
        let mut counts = vec![0u32; ow];
        for y in rows {
            let row = &texture.rgba[y * w * 4..(y + 1) * w * 4];
            for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
                let o = x / factor;
                for c in 0..4 {
                    sums[o * 4 + c] += u32::from(px[c]);
                }
                counts[o] += 1;
            }
        }
        for ox in 0..ow {
            for c in 0..4 {
                out[(oy * ow + ox) * 4 + c] =
                    ((sums[ox * 4 + c] + counts[ox] / 2) / counts[ox]) as u8;
            }
        }
    }
    Some(Texels {
        width: ow as u32,
        height: oh as u32,
        rgba: out,
    })
}

fn linear_table() -> &'static [f32; 256] {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.0)))
}

/// A byte of an sRGB-encoded channel as a linear value.
pub(super) fn decode_srgb(byte: u8) -> f32 {
    linear_table()[usize::from(byte)]
}

impl Texels {
    /// Bilinear lookup at `uv` (origin top left), linear colour and linear alpha.
    pub(super) fn sample(&self, uv: [f32; 2], wrap: (Wrap, Wrap)) -> [f32; 4] {
        let fix = |c: f32| {
            if c.is_finite() {
                c.clamp(-1e6, 1e6)
            } else {
                0.0
            }
        };
        let x = fix(uv[0]) * self.width as f32 - 0.5;
        let y = fix(uv[1]) * self.height as f32 - 0.5;
        let (fx, fy) = (x.floor(), y.floor());
        let (tx, ty) = (x - fx, y - fy);
        let (x0, y0) = (fx as i64, fy as i64);
        let texel = |xi: i64, yi: i64| -> [f32; 4] {
            let xi = wrap_index(xi, self.width, wrap.0);
            let yi = wrap_index(yi, self.height, wrap.1);
            let at = (yi * self.width as usize + xi) * 4;
            let p = &self.rgba[at..at + 4];
            [
                decode_srgb(p[0]),
                decode_srgb(p[1]),
                decode_srgb(p[2]),
                f32::from(p[3]) / 255.0,
            ]
        };
        let (a, b) = (texel(x0, y0), texel(x0 + 1, y0));
        let (c, d) = (texel(x0, y0 + 1), texel(x0 + 1, y0 + 1));
        std::array::from_fn(|k| {
            let top = a[k] + (b[k] - a[k]) * tx;
            let bottom = c[k] + (d[k] - c[k]) * tx;
            top + (bottom - top) * ty
        })
    }
}

fn wrap_index(i: i64, n: u32, wrap: Wrap) -> usize {
    let n = i64::from(n);
    (match wrap {
        Wrap::Repeat => i.rem_euclid(n),
        Wrap::Clamp => i.clamp(0, n - 1),
        Wrap::Mirror => {
            let m = i.rem_euclid(2 * n);
            if m < n { m } else { 2 * n - 1 - m }
        }
    }) as usize
}
