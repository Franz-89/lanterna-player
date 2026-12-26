//! Image conversion for formats libmpv cannot open directly (JPEG XL, JPEG XR, SVG, ICO, CUR, camera RAW).

use std::path::Path;

use crate::error::{CoreError, Result};

use super::format::ImageFormat;

mod cur;
pub(in crate::image) mod ico;
mod jxl;
pub(in crate::image) mod png_out;
mod raw;
mod svg;
#[cfg(windows)]
mod wic;

pub(crate) use raw::Made;

/// Maximum input file size for JPEG XL, ICO and CUR conversions (512 MiB).
pub(in crate::image) const MAX_SOURCE_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum input file size for SVG, both raw and decompressed (64 MiB).
pub(super) const MAX_SVG_BYTES: u64 = 64 * 1024 * 1024;
/// Stack of the thread a decoder runs on (macOS opens files from threads that have 512 KiB).
pub(in crate::image) const DECODER_STACK_BYTES: usize = 8 * 1024 * 1024;
/// The name of the one thread of a pool that decodes and nothing else, made with
/// [`DECODER_STACK_BYTES`] of stack: a converter runs on it, and so does what it does in parallel.
pub(in crate::image) const ONE_THREAD_DECODER: &str = "image-decoder-single";
/// Maximum picture width or height in pixels.
pub(super) const MAX_SIDE: u32 = 65_535;
/// Maximum total pixels per picture.
pub(super) const MAX_PIXELS: u64 = 400_000_000;

/// Converts `source` of `format` into `out` (a PNG or APNG file libmpv can open).
/// `long_side` is the wanted length of the longer side of a drawing (other formats keep their own
/// size). Any decoder panic is caught and returned as an error.
pub(crate) fn convert(
    source: &Path,
    format: ImageFormat,
    out: &Path,
    long_side: Option<u32>,
) -> Result<()> {
    guarded(|| match format {
        ImageFormat::JpegXl => jxl::convert(source, out),
        ImageFormat::Svg => svg::convert(source, out, long_side),
        #[cfg(windows)]
        ImageFormat::JpegXr => wic::convert(source, out),
        #[cfg(not(windows))]
        ImageFormat::JpegXr => Err(CoreError::Unsupported(
            "JPEG XR pictures can only be opened on Windows".into(),
        )),
        ImageFormat::Ico | ImageFormat::Cur => {
            ico::convert(source, format == ImageFormat::Cur, out)
        }
        ImageFormat::Raw => Err(CoreError::Unsupported(
            "a camera file is made by `raw_first` and `raw_full`".into(),
        )),
        _ => Err(CoreError::Unsupported(
            "image format does not need conversion".into(),
        )),
    })
}

/// What the header of a JPEG XL picture says.
pub(in crate::image) struct JxlHeader {
    pub(in crate::image) size: (u32, u32),
    pub(in crate::image) alpha: bool,
    pub(in crate::image) deep: bool,
    pub(in crate::image) animated: bool,
}

/// The header of the JPEG XL file `source`, without decoding its picture.
pub(in crate::image) fn jxl_header(source: &Path) -> Option<JxlHeader> {
    guarded(|| jxl::header(source)).ok()
}

/// The size the drawing `source` is drawn at; `None` for one too large to read for that alone.
pub(in crate::image) fn svg_size(source: &Path) -> Option<(u32, u32)> {
    guarded(|| svg::size(source)).ok()
}

/// The size of the developed picture of the camera file `source`, upright, when its maker's format
/// says it without the sensor data.
pub(in crate::image) fn raw_size(source: &Path) -> Option<(u32, u32)> {
    guarded(|| raw::size(source)).ok()
}

/// Writes into `out` the first picture of the camera file `source` (see [`Made`]): its embedded
/// picture, or its development when it has none worth showing. Any decoder panic is an error.
pub(crate) fn raw_first(source: &Path, out: &Path) -> Result<Made> {
    guarded(|| raw::first(source, out))
}

/// Writes into `out` the development of the camera file `source`, toned to the picture it embeds.
/// Any decoder panic is an error.
pub(crate) fn raw_full(source: &Path, out: &Path) -> Result<()> {
    guarded(|| raw::full(source, out))
}

/// Runs `work` on a thread with [`DECODER_STACK_BYTES`] of stack and waits for it, turning a decoder
/// panic into an error. The caller's own stack can be too small: a stack overflow is not a panic, it
/// ends the app.
fn guarded<T: Send>(work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    // A thread made for decoding has the stack already, and its own pool: a new thread would
    // leave both, and use every core.
    if std::thread::current().name() == Some(ONE_THREAD_DECODER) {
        return std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
            .unwrap_or_else(|_| Err(CoreError::Io("image decoder panicked".into())));
    }
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("image-decoder".into())
            .stack_size(DECODER_STACK_BYTES)
            .spawn_scoped(scope, work)?
            .join()
            .unwrap_or_else(|_| Err(CoreError::Io("image decoder panicked".into())))
    })
}

/// Checks picture dimensions before allocating pixel memory.
pub(in crate::image) fn check_dimensions(width: u32, height: u32) -> Result<()> {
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
pub(in crate::image) fn check_file_size(source: &Path, limit: u64) -> Result<u64> {
    let len = std::fs::metadata(source)?.len();
    if len > limit {
        return Err(CoreError::Io("image file exceeds size limit".into()));
    }
    Ok(len)
}
