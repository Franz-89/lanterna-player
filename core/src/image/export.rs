//! Converting a picture to another format: what a file holds, and its picture taken whole.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::SystemTime;

use crate::convert::Refusal;
use crate::video360::projection;
use crate::video360::unroll::Unroller;

use super::convert;
use super::format::ImageFormat;
use super::orientation::swaps_sides;
use super::save::{
    Carried, Dropped, Extras, Facts, Found, OutputFormat, carry, jpeg_headers, light_exif,
};

mod animation;
mod header;
mod metadata;
mod read;
mod resize;
mod whole;
mod write;

#[cfg(test)]
pub(in crate::image) mod tests;

pub(crate) use animation::{convert_animation, is_kept, keeps};
pub(crate) use metadata::{Held, will_lose};
pub(crate) use read::{Picture, PictureReader};
pub(crate) use resize::shrink_memory;
pub(crate) use write::{Encoders, fits, write};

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
    /// The picture holds the two lenses of a 360 camera, which a new file joins into a sphere: `size`
    /// is that of the sphere.
    pub unrolled: bool,
    /// What a new file will not have, as far as the headers tell.
    pub lost: Vec<Dropped>,
    /// The metadata a new file can take, as far as the headers tell.
    pub(crate) held: Held,
    pub bytes: u64,
    /// When the file was last changed, where the system says it.
    pub modified: Option<SystemTime>,
}

/// What the file at `path` holds, without decoding it.
pub(crate) fn picture_facts(path: &Path) -> Result<PictureFacts, Refusal> {
    let file = std::fs::metadata(path).map_err(|e| Refusal::Unreadable(e.to_string()))?;
    let (bytes, modified) = (file.len(), file.modified().ok());
    let looked = look(path)?;
    let format = looked.facts.sniffed.format;
    let (iptc, comments) = looked
        .jpeg
        .as_ref()
        .map_or((false, false), |jpeg| (jpeg.iptc, jpeg.comments));
    let (mut header, mut lost) = match looked.jpeg {
        Some(jpeg) => (
            header::Header {
                size: jpeg.size,
                transparent: Some(false),
                sixteen: false,
                ..header::Header::default()
            },
            jpeg.lost,
        ),
        None => (header::read(path, format), Vec::new()),
    };
    // A camera file's size and a JPEG XL's are upright already.
    let upright = matches!(format, ImageFormat::Raw | ImageFormat::JpegXl);
    if !upright && swaps_sides(looked.facts.sniffed.orientation) {
        header.size = header.size.map(|(w, h)| (h, w));
    }
    let unrolled = projection::detect_with_meta(path, &looked.facts.meta)
        .is_some_and(|found| found.lenses.is_some());
    if unrolled {
        header.size = header.size.map(Unroller::size_for);
    }
    let frames = frames(path, &looked.facts);
    // The decisions of a save, on what the headers give: the same as [`Picture::lost`].
    let (exif, text_lost) = light_exif(path, &looked.facts);
    lost.extend(text_lost);
    if format == ImageFormat::Tiff && header::has_pages(path) {
        lost.push(Dropped::OtherPictures);
    }
    let size = header.size.unwrap_or((1, 1));
    let same_geometry = looked.facts.sniffed.orientation == 1;
    let Carried {
        mut dropped,
        exif,
        mut xmp,
    } = carry(
        path,
        &looked.facts,
        OutputFormat::Png,
        (size, same_geometry),
        Found { exif, lost },
    );
    // Another one takes its place, which says where the picture lies on the sphere.
    if unrolled && xmp.take().is_some() && !dropped.contains(&Dropped::Xmp) {
        dropped.push(Dropped::Xmp);
    }
    let held = Held {
        exif: exif.map(|block| block.len()),
        xmp: xmp.map(|packet| packet.len()),
        iptc,
        comments,
        texts: header.texts,
        density: header.density || header::print_size(path, format).is_some(),
    };
    Ok(PictureFacts {
        format,
        size: header.size,
        transparent: header.transparent,
        sixteen: header.sixteen,
        frames,
        unrolled,
        lost: dropped,
        held,
        bytes,
        modified,
    })
}

/// How many pictures the file of `facts` shows: 1 for a still, at least 2 for an animation.
fn frames(path: &Path, facts: &Facts) -> u32 {
    if facts.sniffed.animated {
        facts.sniffed.frame_count.unwrap_or(2).max(2)
    } else if facts.sniffed.format == ImageFormat::JpegXl
        && convert::jxl_header(path).is_some_and(|h| h.animated)
    {
        2
    } else {
        1
    }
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
    iptc: bool,
    comments: bool,
}

/// What the picture at `path` is, or why it is not converted.
fn look(path: &Path) -> Result<Looked, Refusal> {
    let facts = Facts::read(path).ok_or(Refusal::NotMedia)?;
    let format = facts.sniffed.format;
    let unsupported = |why: String| Err(Refusal::Unsupported(why));
    match facts.decodable(path) {
        Ok(()) => {}
        Err(_) if format == ImageFormat::JpegXr => {
            return unsupported("JPEG XR pictures can only be read on Windows".into());
        }
        Err(_) if format == ImageFormat::Pnm => {
            return unsupported("floating point pictures cannot be converted".into());
        }
        Err(_) => {
            return unsupported(format!(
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
            iptc: false,
            comments: false,
        };
        if let Some(mut headers) = jpeg_head(path) {
            if headers.components == 4 {
                return unsupported(
                    "a JPEG with four colour components (CMYK) cannot be converted".into(),
                );
            }
            found.size = Some((headers.width, headers.height));
            let extras = Extras::of_jpeg(&mut headers);
            found.iptc = extras.iptc.is_some();
            found.comments = !extras.comments.is_empty();
            found.lost = extras.lost;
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
