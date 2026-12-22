//! The header segments of a JPEG that the editor needs before it decodes the picture: the size,
//! the number of colour components, the EXIF block and the ICC profile.

use crate::error::{CoreError, Result};

const EXIF_HEADER: &[u8] = b"Exif\0\0";
const ICC_NAME: &[u8] = b"ICC_PROFILE\0";
/// Most segments walked before the scan.
const MAX_SEGMENTS: usize = 4096;
/// Most bytes of APP13 and comment segments kept.
const MAX_EXTRA: usize = 1024 * 1024;
/// Largest profile put together from its chunks.
const MAX_PROFILE: usize = 8 * 1024 * 1024;

/// What the segments before the scan say.
#[derive(Debug, Default)]
pub(super) struct Headers {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) components: u8,
    /// The TIFF payload of the first EXIF segment.
    pub(super) exif: Option<Vec<u8>>,
    /// The ICC profile, put together from its chunks.
    pub(super) icc: Option<Vec<u8>>,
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
pub(super) fn headers(data: &[u8]) -> Result<Headers> {
    if !data.starts_with(&[0xFF, 0xD8]) {
        return Err(damaged("no start of image"));
    }
    let mut out = Headers::default();
    let mut chunks: Vec<(u8, u8, &[u8])> = Vec::new();
    let mut pos = 2;
    let mut kept = 0;
    for _ in 0..MAX_SEGMENTS {
        let Some(&[0xFF, mut code]) = data.get(pos..pos + 2) else {
            return Err(damaged("a marker is missing"));
        };
        pos += 2;
        // Fill bytes before the code.
        while code == 0xFF {
            code = *data.get(pos).ok_or_else(|| damaged("cut short"))?;
            pos += 1;
        }
        match code {
            0x00 => return Err(damaged("a stuffed byte before the scan")),
            0x01 | 0xD0..=0xD8 => continue,
            0xD9 => return Err(damaged("no scan")),
            _ => {}
        }
        let length = data
            .get(pos..pos + 2)
            .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
            .ok_or_else(|| damaged("cut short"))?;
        let payload = data
            .get(pos + 2..pos + length)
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
                if let Some(rest) = payload.strip_prefix(ICC_NAME)
                    && let [number, count, data @ ..] = rest
                {
                    chunks.push((*number, *count, data));
                }
            }
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF if out.components == 0 => {
                if payload.len() < 6 {
                    return Err(damaged("a frame header is cut"));
                }
                out.height = u32::from(u16::from_be_bytes([payload[1], payload[2]]));
                out.width = u32::from(u16::from_be_bytes([payload[3], payload[4]]));
                out.components = payload[5];
            }
            _ => {}
        }
        pos += length;
        if code == 0xDA {
            break;
        }
    }
    if out.components == 0 {
        return Err(damaged("no frame before the scan"));
    }
    out.icc = join_profile(chunks)?;
    Ok(out)
}

/// The profile of its chunks (number from 1, count, data): an error when they do not make one.
fn join_profile(mut chunks: Vec<(u8, u8, &[u8])>) -> Result<Option<Vec<u8>>> {
    if chunks.is_empty() {
        return Ok(None);
    }
    chunks.sort_by_key(|(number, _, _)| *number);
    let count = usize::from(chunks[0].1);
    let in_order = chunks.len() == count
        && chunks.iter().enumerate().all(|(i, (number, total, _))| {
            usize::from(*number) == i + 1 && usize::from(*total) == count
        });
    if !in_order {
        return Err(CoreError::Unsupported(
            "the colour profile of the picture is damaged".into(),
        ));
    }
    let size: usize = chunks.iter().map(|(_, _, data)| data.len()).sum();
    if size > MAX_PROFILE {
        return Err(CoreError::Unsupported(
            "the colour profile of the picture is too large".into(),
        ));
    }
    Ok(Some(
        chunks
            .into_iter()
            .flat_map(|(_, _, d)| d.iter().copied())
            .collect(),
    ))
}
