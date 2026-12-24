//! Writes the edited picture as a PNG at its own depth, with its colour description and EXIF.

use std::io::Write;
use std::path::Path;

use super::profile::Profile;
use crate::error::Result;
use crate::image::convert::png_out::{Ancillary, ColorProfile, PngSpec, PngWriter};
use crate::image::edit::{PixelBuf, Samples};

/// Rows of 16 bit samples turned to bytes at a time.
const ROWS_PER_WRITE: usize = 64;

/// Writes `pixels` to `path`, which is replaced if it exists, with `chunks` before the picture data.
pub(super) fn encode_png(
    pixels: &PixelBuf,
    profile: &Profile,
    exif: Option<&[u8]>,
    chunks: Ancillary,
    path: &Path,
) -> Result<()> {
    let (color, depth) = match (pixels.channels(), pixels.samples()) {
        (3, Samples::Eight(_)) => (png::ColorType::Rgb, png::BitDepth::Eight),
        (_, Samples::Eight(_)) => (png::ColorType::Rgba, png::BitDepth::Eight),
        (3, Samples::Sixteen(_)) => (png::ColorType::Rgb, png::BitDepth::Sixteen),
        (_, Samples::Sixteen(_)) => (png::ColorType::Rgba, png::BitDepth::Sixteen),
    };
    let colours = match profile {
        Profile::None => ColorProfile::None,
        Profile::Icc(icc) => ColorProfile::Icc(icc),
        Profile::Cicp(cicp) => ColorProfile::Cicp(*cicp),
    };
    let mut writer = PngWriter::create_with(
        path,
        PngSpec {
            width: pixels.width(),
            height: pixels.height(),
            color,
            depth,
            profile: colours,
            exif,
            animation: None,
        },
        chunks,
    )?;
    match pixels.samples() {
        Samples::Eight(bytes) => writer.write_frame(bytes, None)?,
        Samples::Sixteen(values) => {
            let row = pixels.width() as usize * pixels.channels();
            writer.write_streamed(|out: &mut (dyn Write + Send)| {
                let mut bytes = Vec::with_capacity(row * ROWS_PER_WRITE * 2);
                for rows in values.chunks(row * ROWS_PER_WRITE) {
                    bytes.clear();
                    bytes.extend(rows.iter().flat_map(|v| v.to_be_bytes()));
                    out.write_all(&bytes)?;
                }
                Ok(())
            })?;
        }
    }
    writer.finish()
}
