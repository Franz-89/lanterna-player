//! The header segments of a JPEG that the editor needs before it decodes the picture: the size,
//! the number of colour components, the EXIF block and the ICC profile.

use crate::common::binary::bytes::be16;
use crate::common::binary::jpeg::{Marker, is_frame, marker};
use crate::error::{CoreError, Result};
use crate::image::hdr::join_profile;

const EXIF_HEADER: &[u8] = b"Exif\0\0";
const ICC_NAME: &[u8] = b"ICC_PROFILE\0";
/// Most segments walked before the scan.
const MAX_SEGMENTS: usize = 4096;
/// Most bytes of APP13 and comment segments kept.
const MAX_EXTRA: usize = 1024 * 1024;

/// What the segments before the scan say.
#[derive(Debug, Default)]
pub(in crate::image) struct Headers {
    pub(in crate::image) width: u32,
    pub(in crate::image) height: u32,
    pub(in crate::image) components: u8,
    /// The TIFF payload of the first EXIF segment.
    pub(super) exif: Option<Vec<u8>>,
    /// The ICC profile, put together from its chunks.
    pub(super) icc: Option<Vec<u8>>,
    /// There are chunks that make no profile ([`tolerant_headers`]).
    pub(super) icc_damaged: bool,
    /// The payloads of the APP13 segments.
    pub(super) photoshop: Vec<Vec<u8>>,
    /// The comment segments.
    pub(super) comments: Vec<Vec<u8>>,
    /// More APP13 and comment bytes than are kept were found.
    pub(super) overflow: bool,
}

fn damaged(why: &str) -> CoreError {
    CoreError::Io(format!("the JPEG is damaged: {why}"))
}

/// Walks the segments of `data` up to the scan.
pub(in crate::image) fn headers(data: &[u8]) -> Result<Headers> {
    walk(data, false)
}

/// [`headers`] of a picture that is converted: bytes between the segments that belong to none are
/// passed over, as the decoder does, and a damaged profile is left out.
pub(in crate::image) fn tolerant_headers(data: &[u8]) -> Result<Headers> {
    walk(data, true)
}

fn walk(data: &[u8], tolerant: bool) -> Result<Headers> {
    if !data.starts_with(&[0xFF, 0xD8]) {
        return Err(damaged("no start of image"));
    }
    let mut out = Headers::default();
    let mut icc_segments: Vec<&[u8]> = Vec::new();
    let mut pos = 2;
    let mut kept = 0;
    for _ in 0..MAX_SEGMENTS {
        let mut head = data.get(pos..).unwrap_or_default();
        // Fill bytes before the code.
        while marker(head) == Marker::Fill {
            pos += 1;
            head = &data[pos..];
        }
        let (code, length) = match marker(head) {
            Marker::Standalone(_) | Marker::Fill => {
                pos += 2;
                continue;
            }
            Marker::Terminal(0x00) if tolerant => {
                pos += 2;
                continue;
            }
            Marker::Terminal(0x00) => return Err(damaged("a stuffed byte before the scan")),
            Marker::Terminal(0xD9) => return Err(damaged("no scan")),
            // The scan header is a segment too: it ends the walk.
            Marker::Terminal(code) => (code, be16(head, 2).map(usize::from).unwrap_or(0)),
            Marker::Segment { code, payload } => (code, payload as usize + 2),
            Marker::Invalid if head.first() != Some(&0xFF) => {
                if tolerant && let Some(next) = head.iter().position(|b| *b == 0xFF) {
                    pos += next;
                    continue;
                }
                return Err(damaged("a marker is missing"));
            }
            Marker::Invalid => return Err(damaged("a segment is cut")),
        };
        let payload = head
            .get(4..2 + length)
            .filter(|_| length >= 2)
            .ok_or_else(|| damaged("a segment is cut"))?;
        match code {
            0xE1 if out.exif.is_none() && payload.starts_with(EXIF_HEADER) => {
                out.exif = Some(payload[EXIF_HEADER.len()..].to_vec());
            }
            0xED | 0xFE => {
                kept += payload.len();
                if kept > MAX_EXTRA {
                    out.overflow = true;
                } else if code == 0xFE {
                    out.comments.push(payload.to_vec());
                } else {
                    out.photoshop.push(payload.to_vec());
                }
            }
            0xE2 => {
                // A segment that is too short to hold its chunk numbers is not a chunk.
                if payload.starts_with(ICC_NAME) && payload.len() >= ICC_NAME.len() + 2 {
                    icc_segments.push(payload);
                }
            }
            code if is_frame(code) && out.components == 0 => {
                if payload.len() < 6 {
                    return Err(damaged("a frame header is cut"));
                }
                out.height = u32::from(be16(payload, 1).unwrap_or(0));
                out.width = u32::from(be16(payload, 3).unwrap_or(0));
                out.components = payload[5];
            }
            _ => {}
        }
        pos += 2 + length;
        if code == 0xDA {
            break;
        }
    }
    if out.components == 0 {
        return Err(damaged("no frame before the scan"));
    }
    match profile_of(&icc_segments) {
        Ok(icc) => out.icc = icc,
        Err(_) if tolerant => out.icc_damaged = true,
        Err(error) => return Err(error),
    }
    Ok(out)
}

/// The profile of the `ICC_PROFILE` segments: none when there are none, an error when they do not
/// make one.
fn profile_of(segments: &[&[u8]]) -> Result<Option<Vec<u8>>> {
    if segments.is_empty() {
        return Ok(None);
    }
    join_profile(segments.iter().copied())
        .map(Some)
        .ok_or_else(|| {
            CoreError::Unsupported("the colour profile of the picture is damaged".into())
        })
}
