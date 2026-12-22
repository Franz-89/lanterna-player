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

mod color;
mod develop;
mod embedded;

/// Most pixels of a developed picture: the development holds several float copies of it.
const MAX_RAW_PIXELS: u64 = 150_000_000;
/// An embedded picture with a shorter long side is a thumbnail: not worth showing.
const MIN_PICTURE_SIDE: u32 = 512;
/// An embedded picture is the picture itself from this many hundredths of the sensor's long side.
const WHOLE_PERCENT: u64 = 60;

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
            write_jpeg(&bytes, found, Some(camera.orientation), out)?;
            if is_whole(found.long_side(), camera.sensor.0.max(camera.sensor.1)) {
                Ok(Made::Picture)
            } else {
                Ok(Made::Preview {
                    sensor: camera.sensor,
                })
            }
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
    let exif = embedded::exif_tiff(orientation);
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
