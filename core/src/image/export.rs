//! Converting a picture to another format: what a file holds, and its picture taken whole.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::convert::Refusal;

use super::convert;
use super::format::ImageFormat;
use super::save::{
    Carried, Dropped, Extras, Facts, Found, OutputFormat, carry, jpeg_headers, light_exif,
};

mod header;
mod read;
mod whole;

#[cfg(test)]
mod tests;

#[cfg_attr(not(test), expect(unused_imports))]
pub(crate) use read::{Picture, PictureReader};

/// What the headers of a picture file say, for warnings and for the memory its conversion needs.
pub struct PictureFacts {
    pub format: ImageFormat,
    /// Width and height upright; `None` when the headers do not give them cheaply.
    pub size: Option<(u32, u32)>,
    /// Whether there is an alpha channel; `None` when the headers do not say.
    pub transparent: Option<bool>,
    /// More than 8 bits for each sample.
    pub sixteen: bool,
    /// Pictures of an animation, at least 2 for one whose count is not known; 1 for a still.
    pub frames: u32,
    /// What a new file will not have, as far as the headers tell.
    pub lost: Vec<Dropped>,
    pub bytes: u64,
}

/// What the file at `path` holds, without decoding it.
pub(crate) fn picture_facts(path: &Path) -> Result<PictureFacts, Refusal> {
    let bytes = std::fs::metadata(path)
        .map_err(|e| Refusal::Unreadable(e.to_string()))?
        .len();
    let looked = look(path)?;
    let format = looked.facts.sniffed.format;
    let (mut header, mut lost) = match looked.jpeg {
        Some(jpeg) => (
            header::Header {
                size: jpeg.size,
                transparent: Some(false),
                sixteen: false,
            },
            jpeg.lost,
        ),
        None => (header::read(path, format), Vec::new()),
    };
    // A camera file's size and a JPEG XL's are upright already.
    let upright = matches!(format, ImageFormat::Raw | ImageFormat::JpegXl);
    if !upright && looked.facts.sniffed.orientation >= 5 {
        header.size = header.size.map(|(w, h)| (h, w));
    }
    let mut frames = 1;
    if looked.facts.sniffed.animated {
        frames = looked.facts.sniffed.frame_count.unwrap_or(2).max(2);
    } else if format == ImageFormat::JpegXl && convert::jxl_header(path).is_some_and(|h| h.animated)
    {
        frames = 2;
    }
    // The decisions of a save, on what the headers give: the same as [`Picture::lost`].
    let (exif, text_lost) = light_exif(path, &looked.facts);
    lost.extend(text_lost);
    if format == ImageFormat::Tiff && header::has_pages(path) {
        lost.push(Dropped::OtherPictures);
    }
    let size = header.size.unwrap_or((1, 1));
    let same_geometry = looked.facts.sniffed.orientation == 1;
    let Carried { dropped, .. } = carry(
        path,
        &looked.facts,
        OutputFormat::Png,
        (size, same_geometry),
        Found { exif, lost },
    );
    Ok(PictureFacts {
        format,
        size: header.size,
        transparent: header.transparent,
        sixteen: header.sixteen,
        frames,
        lost: dropped,
        bytes,
    })
}

/// A file that is a picture to convert.
struct Looked {
    facts: Facts,
    jpeg: Option<Jpeg>,
}

/// What the header segments of a JPEG say.
struct Jpeg {
    size: Option<(u32, u32)>,
    lost: Vec<Dropped>,
}

/// What the picture at `path` is, or why it is not converted.
fn look(path: &Path) -> Result<Looked, Refusal> {
    let facts = Facts::read(path).ok_or(Refusal::NotMedia)?;
    let format = facts.sniffed.format;
    let unreadable = |why: String| Err(Refusal::Unreadable(why));
    match facts.decodable(path) {
        Ok(()) => {}
        Err(_) if format == ImageFormat::JpegXr => {
            return unreadable("JPEG XR pictures can only be read on Windows".into());
        }
        Err(_) if format == ImageFormat::Pnm => {
            return unreadable("floating point pictures cannot be converted".into());
        }
        Err(_) => {
            return unreadable(format!(
                "{} pictures cannot be converted",
                format.display_name()
            ));
        }
    }
    let mut jpeg = None;
    if format == ImageFormat::Jpeg {
        let mut found = Jpeg {
            size: None,
            lost: Vec::new(),
        };
        if let Some(mut headers) = jpeg_head(path) {
            if headers.components == 4 {
                return unreadable(
                    "a JPEG with four colour components (CMYK) cannot be converted".into(),
                );
            }
            found.size = Some((headers.width, headers.height));
            found.lost = Extras::of_jpeg(&mut headers).lost;
        }
        jpeg = Some(found);
    }
    Ok(Looked { facts, jpeg })
}

/// The header segments of the JPEG at `path`, from no more of the file than they need.
fn jpeg_head(path: &Path) -> Option<super::save::JpegHeaders> {
    let mut file = File::open(path).ok()?;
    let mut data = Vec::new();
    let mut step = 64 * 1024;
    while data.len() as u64 <= convert::MAX_SOURCE_BYTES {
        let read = (&mut file).take(step).read_to_end(&mut data).ok()?;
        match jpeg_headers(&data) {
            Ok(headers) => return Some(headers),
            Err(_) if read == 0 => break,
            Err(_) => step *= 4,
        }
    }
    None
}
