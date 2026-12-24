//! Whether a JPEG or PNG file is whole: it ends the way its format says. A file that is cut short
//! is still decoded as far as it goes and saved as a copy, but never over itself.

use std::path::Path;

use crate::common::binary::bytes::{be16, be32};
use crate::common::binary::jpeg::{Marker, marker};
use crate::image::convert::{MAX_SOURCE_BYTES, check_file_size};
use crate::image::format::ImageFormat;

/// Most segments, markers or chunks walked.
const MAX_STEPS: usize = 1_000_000;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Whether the file at `path`, of `format`, is whole. Formats other than JPEG and PNG are never
/// overwritten, so they count as whole here.
pub(in crate::image) fn is_complete(path: &Path, format: ImageFormat) -> bool {
    if !matches!(format, ImageFormat::Jpeg | ImageFormat::Png) {
        return true;
    }
    if check_file_size(path, MAX_SOURCE_BYTES).is_err() {
        return false;
    }
    let Ok(data) = std::fs::read(path) else {
        return false;
    };
    match format {
        ImageFormat::Jpeg => jpeg_is_complete(&data),
        _ => png_is_complete(&data),
    }
}

/// Whether the first picture of `data` has its end of image marker after all its scans.
pub(super) fn jpeg_is_complete(data: &[u8]) -> bool {
    if !data.starts_with(&[0xFF, 0xD8]) {
        return false;
    }
    let mut pos = 2;
    for _ in 0..MAX_STEPS {
        // Entropy-coded data runs to the next `0xFF`; a stuffed byte, a restart marker and a fill
        // byte in it are data.
        let Some(at) = data
            .get(pos..)
            .and_then(|d| d.iter().position(|&b| b == 0xFF))
        else {
            return false;
        };
        pos += at;
        match marker(&data[pos..]) {
            Marker::Fill => pos += 1,
            Marker::Standalone(_) | Marker::Terminal(0x00) => pos += 2,
            Marker::Terminal(0xD9) => return true,
            // A scan header is a segment that `marker` does not measure.
            Marker::Terminal(_) => {
                let Some(next) = scan_header_end(data, pos) else {
                    return false;
                };
                pos = next;
            }
            Marker::Segment { payload, .. } => {
                let Some(next) = usize::try_from(payload)
                    .ok()
                    .and_then(|p| pos.checked_add(4 + p))
                    .filter(|n| *n <= data.len())
                else {
                    return false;
                };
                pos = next;
            }
            Marker::Invalid => return false,
        }
    }
    false
}

/// Where the scan header that starts at `pos` ends, when it lies in `data`.
fn scan_header_end(data: &[u8], pos: usize) -> Option<usize> {
    let length = usize::from(be16(data, pos + 2)?);
    let end = pos.checked_add(2 + length)?;
    (length >= 2 && end <= data.len()).then_some(end)
}

/// Whether `data` is a PNG whose chunks run in order, every one inside the file, to the `IEND`.
fn png_is_complete(data: &[u8]) -> bool {
    if !data.starts_with(PNG_SIGNATURE) {
        return false;
    }
    let mut pos = PNG_SIGNATURE.len();
    for _ in 0..MAX_STEPS {
        let Some(head) = data.get(pos..pos + 8) else {
            return false;
        };
        let length = be32(head, 0).unwrap_or(0) as usize;
        let Some(next) = pos
            .checked_add(12)
            .and_then(|n| n.checked_add(length))
            .filter(|n| *n <= data.len())
        else {
            return false;
        };
        if &head[4..] == b"IEND" {
            return true;
        }
        pos = next;
    }
    false
}
