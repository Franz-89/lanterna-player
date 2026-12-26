//! The alpha plane of a HEIC or AVIF picture: an auxiliary picture of its own, which libmpv does
//! not join to the colour.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use image::{ImageBuffer, Luma, imageops};

use crate::engine::mpv::MpvLib;
use crate::error::{CoreError, Result};
use crate::image::Sniffed;
use crate::image::decoder::{Decoder, Which};
use crate::image::edit::{PixelBuf, Samples, picture_samples};
use crate::image::format::ImageFormat;
use crate::image::heif;

use super::orient;

/// The alpha plane the headers of the picture at `path` name; `None` for one that has none.
pub(super) fn plane(path: &Path, format: ImageFormat) -> Option<heif::AlphaItem> {
    if !matches!(format, ImageFormat::Heif | ImageFormat::Avif) {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    heif::alpha_item(&mut file, len)
}

/// [`join`] with a libmpv of its own, started only for a picture that has an alpha plane.
pub(super) fn join_alone(
    lib: &Arc<MpvLib>,
    cache_dir: &Path,
    path: &Path,
    sniffed: &Sniffed,
    cancel: &AtomicBool,
    pixels: &mut PixelBuf,
) -> Result<()> {
    if pixels.channels() == 4 || plane(path, sniffed.format).is_none() {
        return Ok(());
    }
    let mut decoder = Decoder::start(lib, cache_dir)?;
    join(&mut decoder, path, sniffed, cancel, pixels)
}

/// Gives `pixels`, the upright colour of the picture at `path`, the alpha plane the file has for
/// it: turned as the colour is, brought to its size, and with the colour straight.
pub(super) fn join(
    decoder: &mut Decoder,
    path: &Path,
    sniffed: &Sniffed,
    cancel: &AtomicBool,
    pixels: &mut PixelBuf,
) -> Result<()> {
    if pixels.channels() == 4 {
        return Ok(());
    }
    let Some(alpha) = plane(path, sniffed.format) else {
        return Ok(());
    };
    // The tracks of an animation are not numbered as its items are.
    if alpha.moving {
        return Err(CoreError::Unsupported(
            "the transparency of an animation cannot be read".into(),
        ));
    }
    let which = alpha.group.map_or(Which::Item(alpha.item), Which::Group);
    let stored = Sniffed {
        orientation: alpha.orientation,
        ..*sniffed
    };
    let (decoded, limited) = decoder.decode_stored(path, &stored, which, cancel)?;
    let plane = match limited {
        Some(bits) => full_range(&decoded.pixels, bits)?,
        None => decoded.pixels,
    };
    // In the frame of the stored colour, so turned as the colour is.
    let plane = orient::upright(plane, sniffed.orientation)?;
    *pixels = with_alpha(pixels, &plane, alpha.premultiplied)?;
    Ok(())
}

/// A plane whose samples of `bits` bits have the limited range, brought to the full one.
fn full_range(stored: &PixelBuf, bits: u32) -> Result<PixelBuf> {
    // Black and white of that range, as parts of the whole one.
    let step = f64::from(1u32 << bits.clamp(8, 16).saturating_sub(8));
    let max = f64::from((1u32 << bits.clamp(8, 16)) - 1);
    let (black, white) = (16.0 * step / max, 235.0 * step / max);
    let full = wide(stored).map(|v| {
        let value = (f64::from(v) / 65_535.0 - black) / (white - black);
        (value.clamp(0.0, 1.0) * 65_535.0).round() as u16
    });
    PixelBuf::new(
        stored.width(),
        stored.height(),
        stored.channels(),
        Samples::Sixteen(full.collect()),
    )
}

/// The samples in 16 bits.
fn wide(pixels: &PixelBuf) -> impl Iterator<Item = u16> {
    let (eight, sixteen): (&[u8], &[u16]) = match pixels.samples() {
        Samples::Eight(v) => (v, &[]),
        Samples::Sixteen(v) => (&[], v),
    };
    let eight = eight.iter().map(|v| u16::from(*v) * 257);
    eight.chain(sixteen.iter().copied())
}

/// `colour` with the gray of `plane` as its alpha, in 16 bits when one of them needs it.
fn with_alpha(colour: &PixelBuf, plane: &PixelBuf, premultiplied: bool) -> Result<PixelBuf> {
    let (width, height) = (colour.width(), colour.height());
    // An 8 bit value brought to 16 bits is a multiple of 257.
    let deep = matches!(colour.samples(), Samples::Sixteen(_)) || wide(plane).any(|v| v % 257 != 0);
    let samples = picture_samples(width, height, 4, if deep { 2 } else { 1 })?;
    // The three are alike where the plane has no chroma.
    let gray: Vec<u16> = wide(plane).skip(1).step_by(plane.channels()).collect();
    let gray = ImageBuffer::<Luma<u16>, _>::from_raw(plane.width(), plane.height(), gray)
        .ok_or_else(|| CoreError::Io("the alpha plane is not whole".into()))?;
    let gray = if gray.dimensions() == (width, height) {
        gray
    } else {
        imageops::resize(&gray, width, height, imageops::FilterType::Triangle)
    };
    let max: u32 = if deep { 65_535 } else { 255 };
    let mut out = Vec::with_capacity(samples);
    let mut rgb = wide(colour);
    for alpha in gray.as_raw() {
        let alpha = (u32::from(*alpha) * max + 32_767) / 65_535;
        for _ in 0..colour.channels() {
            let value = u32::from(rgb.next().unwrap_or_default());
            let value = (value * max + 32_767) / 65_535;
            let straight = if premultiplied && alpha > 0 {
                ((u64::from(value) * u64::from(max) + u64::from(alpha / 2)) / u64::from(alpha))
                    .min(u64::from(max)) as u32
            } else {
                value
            };
            out.push(straight as u16);
        }
        out.push(alpha as u16);
    }
    let samples = if deep {
        Samples::Sixteen(out)
    } else {
        Samples::Eight(out.into_iter().map(|v| v as u8).collect())
    };
    PixelBuf::new(width, height, 4, samples)
}
