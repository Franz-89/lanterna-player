//! Whether a JPEG or PNG file is whole: it ends the way its format says. A file that is cut short
//! is still decoded as far as it goes and saved as a copy, but never over itself.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::common::binary::bytes::{be16, be32};
use crate::common::binary::jpeg::{Marker, is_frame, marker};
use crate::image::convert::{MAX_SOURCE_BYTES, check_file_size};
use crate::image::format::ImageFormat;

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

/// The bytes that end a GIF and a PNG.
pub(in crate::image) const GIF_END: &[u8] = b";";
pub(in crate::image) const PNG_END: &[u8] = b"\0\0\0\0IEND\xAE\x42\x60\x82";

/// A file and, after it, what it lacks of the mark its format ends with: that may be all that is
/// missing. What is cut before the mark still ends too soon for its decoder.
pub(in crate::image) struct Ended {
    file: File,
    /// Not read yet.
    lacks: &'static [u8],
    whole: bool,
}

impl Ended {
    /// `end` is [`GIF_END`] or [`PNG_END`].
    pub(in crate::image) fn new(mut file: File, end: &'static [u8]) -> std::io::Result<Self> {
        let len = file.seek(SeekFrom::End(0))?;
        let mut last = vec![0; end.len().min(len as usize)];
        file.seek(SeekFrom::Start(len - last.len() as u64))?;
        file.read_exact(&mut last)?;
        file.seek(SeekFrom::Start(0))?;
        // Fewer than five bytes are more likely the last ones of something else.
        let there = (end.len().min(5)..=end.len())
            .rev()
            .find(|n| last.ends_with(&end[..*n]));
        let lacks = &end[there.unwrap_or(0)..];
        Ok(Ended {
            file,
            lacks,
            whole: lacks.is_empty(),
        })
    }

    /// Whether the file has the mark itself.
    pub(in crate::image) fn is_whole(&self) -> bool {
        self.whole
    }
}

impl Read for Ended {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        match self.file.read(into)? {
            0 => self.lacks.read(into),
            read => Ok(read),
        }
    }
}

/// The decoder of PNG asks for it, and never uses it.
impl Seek for Ended {
    fn seek(&mut self, _to: SeekFrom) -> std::io::Result<u64> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// Whether the first picture of `data` has its end of image marker after all its scans.
pub(super) fn jpeg_is_complete(data: &[u8]) -> bool {
    walk(data, |_, _| {})
}

/// Whether the scans of `data` that begin bring every coefficient of every component to its last
/// bit. A JPEG cut between two of its scans has all that they bring, and lacks others.
pub(super) fn all_scans_begin(data: &[u8]) -> bool {
    // The components, and the coefficients each still lacks.
    let mut lacks: Vec<(u8, u64)> = Vec::new();
    let mut progressive = false;
    walk(data, |code, payload| {
        if is_frame(code) && lacks.is_empty() {
            progressive = matches!(code, 0xC2 | 0xC6 | 0xCA | 0xCE);
            let components = payload.get(6..).unwrap_or_default().as_chunks::<3>().0;
            lacks.extend(components.iter().map(|c| (c[0], u64::MAX)));
        }
        let Some((&count, rest)) = payload.split_first().filter(|_| code == 0xDA) else {
            return;
        };
        let Some((components, &[first, last, bits, ..])) =
            rest.split_at_checked(2 * usize::from(count))
        else {
            return;
        };
        let brought = if !progressive {
            u64::MAX
        } else if bits & 0x0F == 0 && first <= last && last < 64 {
            u64::MAX >> (63 - (last - first)) << first
        } else {
            0
        };
        for (id, lacks) in &mut lacks {
            if components.iter().step_by(2).any(|c| c == id) {
                *lacks &= !brought;
            }
        }
    });
    !lacks.is_empty() && lacks.iter().all(|(_, lacks)| *lacks == 0)
}

/// Gives `on` the code and the payload of each segment and scan header of the first picture of
/// `data`, and returns whether its end of image marker comes after them.
fn walk(data: &[u8], mut on: impl FnMut(u8, &[u8])) -> bool {
    if !data.starts_with(&[0xFF, 0xD8]) {
        return false;
    }
    let mut pos = 2;
    // Each step moves forward.
    loop {
        // Entropy-coded data runs to the next `0xFF`; a stuffed byte, a restart marker and a fill
        // byte in it are data.
        let Some(at) = data
            .get(pos..)
            .and_then(|d| d.iter().position(|&b| b == 0xFF))
        else {
            return false;
        };
        pos += at;
        let (code, next) = match marker(&data[pos..]) {
            Marker::Fill => {
                pos += 1;
                continue;
            }
            Marker::Standalone(_) | Marker::Terminal(0x00) => {
                pos += 2;
                continue;
            }
            Marker::Terminal(0xD9) => return true,
            // A scan header is a segment that `marker` does not measure.
            Marker::Terminal(code) => (code, scan_header_end(data, pos)),
            Marker::Segment { code, payload } => {
                let next = usize::try_from(payload)
                    .ok()
                    .and_then(|p| pos.checked_add(4 + p))
                    .filter(|n| *n <= data.len());
                (code, next)
            }
            Marker::Invalid => return false,
        };
        let Some(next) = next else {
            return false;
        };
        on(code, data.get(pos + 4..next).unwrap_or_default());
        pos = next;
    }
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
    // Each step moves forward.
    loop {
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
}
