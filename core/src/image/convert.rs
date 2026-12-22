//! Image conversion for formats libmpv cannot open directly (JPEG XL, SVG, CUR).

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use crate::error::{CoreError, Result};

use super::format::ImageFormat;

mod cur;
mod jxl;
mod png_out;
mod svg;

/// Maximum input file size for JPEG XL and CUR conversions (512 MiB).
pub(super) const MAX_SOURCE_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum input file size for SVG, both raw and decompressed (64 MiB).
pub(super) const MAX_SVG_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum picture width or height in pixels.
pub(super) const MAX_SIDE: u32 = 65_535;
/// Maximum total pixels per picture.
pub(super) const MAX_PIXELS: u64 = 400_000_000;

/// Converts `source` of `format` into `out` (a PNG/APNG or ICO file libmpv can open).
/// `long_side` is the wanted length of the longer side of a drawing (other formats keep their own
/// size). Any decoder panic is caught and returned as an error.
pub(crate) fn convert(
    source: &Path,
    format: ImageFormat,
    out: &Path,
    long_side: Option<u32>,
) -> Result<()> {
    match catch_unwind(AssertUnwindSafe(|| match format {
        ImageFormat::JpegXl => jxl::convert(source, out),
        ImageFormat::Svg => svg::convert(source, out, long_side),
        ImageFormat::Cur => cur::convert(source, out),
        _ => Err(CoreError::Unsupported(
            "image format does not need conversion".into(),
        )),
    })) {
        Ok(result) => result,
        Err(_) => Err(CoreError::Io("image decoder panicked".into())),
    }
}

/// Checks picture dimensions before allocating pixel memory.
pub(super) fn check_dimensions(width: u32, height: u32) -> Result<()> {
    if width == 0 || height == 0 {
        return Err(CoreError::Io("image has zero size".into()));
    }
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(CoreError::Io("image dimensions exceed limit".into()));
    }
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    if pixels > MAX_PIXELS {
        return Err(CoreError::Io("image pixel count exceeds limit".into()));
    }
    Ok(())
}

/// Verifies `source` is not larger than `limit` bytes before reading it.
pub(super) fn check_file_size(source: &Path, limit: u64) -> Result<u64> {
    let len = std::fs::metadata(source)?.len();
    if len > limit {
        return Err(CoreError::Io("image file exceeds size limit".into()));
    }
    Ok(len)
}
