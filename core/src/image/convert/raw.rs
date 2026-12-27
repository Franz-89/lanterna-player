//! Camera RAW files: shown through the picture the camera embedded in them, or developed.

use std::fmt::Display;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;

use rawler::decoders::{Decoder, RawDecodeParams};
use rawler::rawsource::RawSource;

use super::png_out::{ColorProfile, PngSpec, PngWriter};
use super::{MAX_SOURCE_BYTES, check_dimensions, check_file_size};
use crate::error::{CoreError, Result};
use crate::image::orientation::{exif_tiff, swaps_sides};

mod color;
mod develop;
mod embedded;

/// Most pixels of a developed picture: the development holds several float copies of it.
const MAX_RAW_PIXELS: u64 = 150_000_000;
/// An embedded picture with a shorter long side is a thumbnail: not worth showing.
const MIN_PICTURE_SIDE: u32 = 512;
/// An embedded picture is the picture itself from this many hundredths of the sensor's long side.
const WHOLE_PERCENT: u64 = 60;
/// Share of a small preview that is left when its bars are cut: with less it was not bars, with
/// more there is nothing worth cutting.
const MIN_KEPT: f64 = 0.7;
const MAX_KEPT: f64 = 0.98;
/// JPEG quality of a preview written again.
const PREVIEW_QUALITY: u8 = 95;

/// What the first picture of a camera file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Made {
    /// The embedded picture, large enough to show as it is.
    Picture,
    /// A small embedded picture that stands in for a development of `sensor` pixels (the size the
    /// developed picture has, before its orientation turns it) until that is made.
    Preview { sensor: (u32, u32) },
    /// The file had no picture worth showing: this is its development.
    Developed,
}

/// A camera file read by rawler.
struct Camera {
    source: RawSource,
    decoder: Box<dyn Decoder>,
    /// Size of the developed picture, before its orientation turns it.
    sensor: (u32, u32),
    /// EXIF orientation (`1..=8`) of the camera's own metadata.
    orientation: u8,
}

pub(super) fn rawler_error(e: impl Display) -> CoreError {
    CoreError::Io(e.to_string())
}

fn read(source: &Path) -> Result<Arc<Vec<u8>>> {
    check_file_size(source, MAX_SOURCE_BYTES)?;
    Ok(Arc::new(std::fs::read(source)?))
}

/// Opens `bytes` (the file `path`) with rawler: the decoder, and the size and orientation of the
/// picture it develops. The sensor data is not decoded, except for the makers whose decoder cannot
/// say that without it (it fails on a file read in outline): those are read in full.
fn open(bytes: &Arc<Vec<u8>>, path: &Path) -> Result<Camera> {
    let source = RawSource::new_from_shared_vec(Arc::clone(bytes)).with_path(path);
    let mut decoder = rawler::get_decoder(&source).map_err(rawler_error)?;
    let params = RawDecodeParams::default();
    let outline = catch_unwind(AssertUnwindSafe(|| {
        decoder.raw_image(&source, &params, true)
    }));
    let shape = match outline {
        Ok(Ok(shape)) => shape,
        // The decoder state is not trusted after a panic.
        Ok(Err(_)) | Err(_) => {
            decoder = rawler::get_decoder(&source).map_err(rawler_error)?;
            decoder
                .raw_image(&source, &params, false)
                .map_err(rawler_error)?
        }
    };
    let area = shape.crop_area.or(shape.active_area);
    let (width, height) = area.map_or((shape.width, shape.height), |a| (a.d.w, a.d.h));
    let (width, height) = (
        u32::try_from(width).unwrap_or(u32::MAX),
        u32::try_from(height).unwrap_or(u32::MAX),
    );
    check_dimensions(width, height)?;
    check_dimensions(
        u32::try_from(shape.width).unwrap_or(u32::MAX),
        u32::try_from(shape.height).unwrap_or(u32::MAX),
    )?;
    if u64::from(width) * u64::from(height) > MAX_RAW_PIXELS {
        return Err(CoreError::Io("image pixel count exceeds limit".into()));
    }
    let orientation = match shape.orientation.to_u16() {
        o @ 1..=8 => o as u8,
        _ => 1,
    };
    Ok(Camera {
        source,
        decoder,
        sensor: (width, height),
        orientation,
    })
}

/// Whether an embedded picture of `long` pixels on its long side shows the whole picture of a
/// sensor whose developed picture has `sensor_long`.
fn is_whole(long: u32, sensor_long: u32) -> bool {
    u64::from(long) * 100 >= u64::from(sensor_long) * WHOLE_PERCENT
}

/// Writes into `out` the first picture of the camera file `source`: its embedded JPEG as it is
/// when that has at least 60% of the sensor's long side, a smaller embedded one for a development
/// to follow, and a development when there is none.
pub(super) fn first(source: &Path, out: &Path) -> Result<Made> {
    let bytes = read(source)?;
    let any = embedded::largest(&bytes);
    let shown = any.as_ref().filter(|e| e.long_side() >= MIN_PICTURE_SIDE);
    let camera = open(&bytes, source);
    match (shown, camera) {
        (Some(found), Ok(camera)) => {
            if is_whole(found.long_side(), camera.sensor.0.max(camera.sensor.1)) {
                write_jpeg(&bytes, found, Some(camera.orientation), out)?;
                return Ok(Made::Picture);
            }
            write_preview(&bytes, found, &camera, out)?;
            Ok(Made::Preview {
                sensor: camera.sensor,
            })
        }
        (Some(found), Err(e)) => {
            log::debug!("camera file read without rawler: {e}");
            write_jpeg(&bytes, found, None, out)?;
            Ok(Made::Picture)
        }
        (None, camera) => {
            let camera = camera?;
            develop_into(&bytes, any.as_ref(), &camera, out)?;
            Ok(Made::Developed)
        }
    }
}

/// The size of the developed picture of `source`, upright. The file is mapped and only its
/// description read; a maker whose decoder needs the sensor data for that gives an error.
pub(super) fn size(source: &Path) -> Result<(u32, u32)> {
    check_file_size(source, MAX_SOURCE_BYTES)?;
    let file = RawSource::new(source)?;
    let decoder = rawler::get_decoder(&file).map_err(rawler_error)?;
    let shape = decoder
        .raw_image(&file, &RawDecodeParams::default(), true)
        .map_err(rawler_error)?;
    let area = shape.crop_area.or(shape.active_area);
    let (width, height) = area.map_or((shape.width, shape.height), |a| (a.d.w, a.d.h));
    let side = |v: usize| u32::try_from(v).map_err(|_| CoreError::Io("image too large".into()));
    let (width, height) = (side(width)?, side(height)?);
    Ok(if swaps_sides(shape.orientation.to_u16() as u8) {
        (height, width)
    } else {
        (width, height)
    })
}

/// Writes into `out` the development of the camera file `source`, toned to the picture it embeds.
pub(super) fn full(source: &Path, out: &Path) -> Result<()> {
    let bytes = read(source)?;
    let any = embedded::largest(&bytes);
    let camera = open(&bytes, source)?;
    develop_into(&bytes, any.as_ref(), &camera, out)
}

/// Develops `camera` into the PNG `out`, in the orientation the embedded picture `found` shows
/// (the camera's own without one).
fn develop_into(
    bytes: &[u8],
    found: Option<&embedded::Embedded>,
    camera: &Camera,
    out: &Path,
) -> Result<()> {
    let orientation = found
        .and_then(|e| e.orientation)
        .unwrap_or(camera.orientation);
    let reference = found.and_then(|e| {
        develop::Reference::new(&bytes[e.range.clone()], orientation)
            .inspect_err(|err| log::debug!("embedded picture not used as a reference: {err}"))
            .ok()
    });
    let rendered = develop::render(camera, orientation, reference.as_ref())?;
    let exif = exif_tiff(orientation);
    let mut writer = PngWriter::create(
        out,
        PngSpec {
            width: rendered.width,
            height: rendered.height,
            color: png::ColorType::Rgb,
            depth: png::BitDepth::Eight,
            profile: ColorProfile::None,
            exif: (orientation != 1).then_some(&exif[..]),
            animation: None,
        },
    )?;
    writer.write_frame(&rendered.rgb, None)?;
    writer.finish()
}

/// The part of a `width` x `height` preview that has the shape of `sensor`, as `(x, y, width,
/// height)`: cameras put black bars around a preview of another shape, and the picture would seem
/// to grow when its development replaces it. `None` when the shape fits as it is, or is so
/// different that it is not a matter of bars.
fn inside_bars((width, height): (u32, u32), sensor: (u32, u32)) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = (f64::from(width), f64::from(height));
    let aspect = f64::from(sensor.0) / f64::from(sensor.1);
    let (kept_w, kept_h) = if w / h > aspect {
        (h * aspect, h)
    } else {
        (w, w / aspect)
    };
    let kept = kept_w * kept_h / (w * h);
    if !(MIN_KEPT..MAX_KEPT).contains(&kept) {
        return None;
    }
    let (kept_w, kept_h) = (
        (kept_w.round() as u32).clamp(1, width),
        (kept_h.round() as u32).clamp(1, height),
    );
    Some(((width - kept_w) / 2, (height - kept_h) / 2, kept_w, kept_h))
}

/// Writes the small embedded picture `found` into `out`, without the bars around it.
fn write_preview(
    bytes: &[u8],
    found: &embedded::Embedded,
    camera: &Camera,
    out: &Path,
) -> Result<()> {
    let Some((x, y, width, height)) = inside_bars((found.width, found.height), camera.sensor)
    else {
        return write_jpeg(bytes, found, Some(camera.orientation), out);
    };
    let decoded =
        image::load_from_memory_with_format(&bytes[found.range.clone()], image::ImageFormat::Jpeg)
            .map_err(rawler_error)?;
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, PREVIEW_QUALITY)
        .encode_image(&decoded.crop_imm(x, y, width, height).into_rgb8())
        .map_err(rawler_error)?;
    let cut = embedded::Embedded {
        range: 0..jpeg.len(),
        width,
        height,
        orientation: None,
    };
    let orientation = found.orientation.unwrap_or(camera.orientation);
    write_jpeg(&jpeg, &cut, Some(orientation), out)
}

/// Writes the embedded picture `found` into `out`; with an orientation block of `camera_orientation`
/// when the picture has none of its own and the camera's is not the upright one.
fn write_jpeg(
    bytes: &[u8],
    found: &embedded::Embedded,
    camera_orientation: Option<u8>,
    out: &Path,
) -> Result<()> {
    let insert = camera_orientation.filter(|o| *o != 1 && found.orientation.is_none());
    let mut file = BufWriter::new(File::create(out)?);
    embedded::write(bytes, found, insert, &mut file)?;
    file.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests;
