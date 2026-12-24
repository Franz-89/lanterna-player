//! Textures made of channels of other images: each source is decoded once, only the channels that
//! are used are kept (one byte a pixel), and the smaller ones are scaled up to the biggest.

use rayon::prelude::*;

use super::{DecodedTexture, bad_texture};
use crate::model3d::error::ModelError;
use crate::model3d::scene::{Combine, Fill, TextureSource};

/// The channels of a combine that come from images, as planes of one byte a pixel.
pub(super) struct Gathered {
    /// One entry per channel: a plane and its size, or the constant.
    planes: [Plane; 4],
    pub width: u32,
    pub height: u32,
}

enum Plane {
    Value(u8),
    Bytes {
        data: Vec<u8>,
        width: u32,
        height: u32,
    },
}

fn same(a: &TextureSource, b: &TextureSource) -> bool {
    match (a, b) {
        (TextureSource::Embedded { bytes: x, .. }, TextureSource::Embedded { bytes: y, .. }) => {
            std::sync::Arc::ptr_eq(x, y) || x == y
        }
        _ => a == b,
    }
}

/// The values of a channel of `image` as `scale * v + bias`, clamped.
fn plane_of(image: &DecodedTexture, channel: u8, scale: f32, bias: f32) -> Vec<u8> {
    let table: Vec<u8> = (0..256)
        .map(|v| ((scale * (v as f32 / 255.0) + bias).clamp(0.0, 1.0) * 255.0).round() as u8)
        .collect();
    let c = usize::from(channel.min(3));
    image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| table[usize::from(p[c])])
        .collect()
}

/// Decodes each distinct image of `combine` once with `load` and keeps what is used of it. The
/// images are decoded one after the other, so only one of them is whole in memory. An image that
/// cannot be read leaves its channels at the full value, which changes nothing of the material's
/// own numbers, as long as another one can.
pub(super) fn gather(
    combine: &Combine,
    mut load: impl FnMut(&TextureSource) -> Result<DecodedTexture, ModelError>,
) -> Result<Gathered, ModelError> {
    let mut seen: Vec<&TextureSource> = Vec::new();
    for fill in &combine.rgba {
        if let Fill::Channel { source, .. } = fill
            && !seen.iter().any(|s| same(s, source))
        {
            seen.push(source);
        }
    }
    let mut planes: [Plane; 4] = std::array::from_fn(|_| Plane::Value(255));
    let (mut failed, mut decoded) = (None, false);
    for source in seen {
        let image = match load(source) {
            Ok(image)
                if !image.rgba.is_empty()
                    && image.rgba.len() == image.width as usize * image.height as usize * 4 =>
            {
                image
            }
            Ok(_) => {
                failed.get_or_insert(bad_texture("an image of a combined texture is empty"));
                continue;
            }
            Err(e) => {
                failed.get_or_insert(e);
                continue;
            }
        };
        decoded = true;
        for (k, fill) in combine.rgba.iter().enumerate() {
            if let Fill::Channel {
                source: s,
                channel,
                scale,
                bias,
            } = fill
                && same(s, source)
            {
                planes[k] = Plane::Bytes {
                    data: plane_of(&image, *channel, *scale, *bias),
                    width: image.width,
                    height: image.height,
                };
            }
        }
    }
    if let (Some(error), false) = (failed, decoded) {
        return Err(error);
    }
    for (k, fill) in combine.rgba.iter().enumerate() {
        if let Fill::Value(v) = fill {
            planes[k] = Plane::Value(*v);
        }
    }
    let (mut width, mut height, mut best) = (1u32, 1u32, 0u64);
    for p in &planes {
        if let Plane::Bytes {
            width: w,
            height: h,
            ..
        } = p
            && u64::from(*w) * u64::from(*h) > best
        {
            (width, height, best) = (*w, *h, u64::from(*w) * u64::from(*h));
        }
    }
    Ok(Gathered {
        planes,
        width,
        height,
    })
}

impl Gathered {
    /// Bytes of the finished image.
    pub fn output_bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }

    /// The finished image.
    pub fn build(self) -> DecodedTexture {
        let (w, h) = (self.width as usize, self.height as usize);
        let mut rgba = vec![255u8; w * h * 4];
        for (k, plane) in self.planes.into_iter().enumerate() {
            match plane {
                Plane::Value(v) => rgba.par_chunks_mut(4 * 4096).for_each(|row| {
                    row.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[k] = v);
                }),
                Plane::Bytes {
                    data,
                    width,
                    height,
                } => {
                    let (sw, sh) = (width as usize, height as usize);
                    if (sw, sh) == (w, h) {
                        rgba.par_chunks_mut(4 * 4096)
                            .enumerate()
                            .for_each(|(c, chunk)| {
                                for (i, p) in chunk.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                                    p[k] = data[c * 4096 + i];
                                }
                            });
                    } else {
                        rgba.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
                            scaled_row(&data, sw, sh, w, h, y, k, row);
                        });
                    }
                }
            }
        }
        DecodedTexture {
            width: self.width,
            height: self.height,
            rgba,
        }
    }
}

/// One row of a plane scaled to `w` x `h` with bilinear filtering, written to channel `k`.
#[allow(clippy::too_many_arguments)]
fn scaled_row(
    data: &[u8],
    sw: usize,
    sh: usize,
    w: usize,
    h: usize,
    y: usize,
    k: usize,
    row: &mut [u8],
) {
    let fy = ((y as f32 + 0.5) * sh as f32 / h as f32 - 0.5).clamp(0.0, (sh - 1) as f32);
    let (y0, ty) = (fy as usize, fy.fract());
    let y1 = (y0 + 1).min(sh - 1);
    for (x, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate().take(w) {
        let fx = ((x as f32 + 0.5) * sw as f32 / w as f32 - 0.5).clamp(0.0, (sw - 1) as f32);
        let (x0, tx) = (fx as usize, fx.fract());
        let x1 = (x0 + 1).min(sw - 1);
        let at = |xx: usize, yy: usize| f32::from(data[yy * sw + xx]);
        let top = at(x0, y0) + (at(x1, y0) - at(x0, y0)) * tx;
        let bottom = at(x0, y1) + (at(x1, y1) - at(x0, y1)) * tx;
        p[k] = (top + (bottom - top) * ty).round() as u8;
    }
}
