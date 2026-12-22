//! Whether a JPEG or PNG file is whole: it ends the way its format says. A file that is cut short
//! is still decoded as far as it goes and saved as a copy, but never over itself.

use std::path::Path;

use crate::image::convert::{MAX_SOURCE_BYTES, check_file_size};
use crate::image::format::ImageFormat;

/// Most segments, markers or chunks walked.
const MAX_STEPS: usize = 1_000_000;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Whether the file at `path`, of `format`, is whole. Formats other than JPEG and PNG are never
/// overwritten, so they count as whole here.
pub(super) fn is_complete(path: &Path, format: ImageFormat) -> bool {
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
        // A marker: fill bytes, then its code.
        let Some(at) = data
            .get(pos..)
            .and_then(|d| d.iter().position(|&b| b == 0xFF))
        else {
            return false;
        };
        pos += at;
        while data.get(pos) == Some(&0xFF) {
            pos += 1;
        }
        let Some(&code) = data.get(pos) else {
            return false;
        };
        pos += 1;
        match code {
            // A stuffed byte or a restart marker inside the data of a scan.
            0x00 | 0xD0..=0xD8 | 0x01 => {}
            0xD9 => return true,
            _ => {
                let Some(length) = data
                    .get(pos..pos + 2)
                    .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
                else {
                    return false;
                };
                if length < 2 || pos + length > data.len() {
                    return false;
                }
                pos += length;
            }
        }
    }
    false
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
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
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
