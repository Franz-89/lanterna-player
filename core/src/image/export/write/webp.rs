//! WebP by libwebp on one thread, and the container that carries its profile and metadata.

use std::borrow::Cow;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::convert::{Failure, Quality};
use crate::image::edit::Samples;
use crate::image::save::icc_of;

use super::super::Picture;
use super::Raster;

/// How hard libwebp looks for a smaller file, from 0 to 6.
const METHOD: i32 = 4;
/// For the frames of an animation: as faithful, in about half the time and some 6% more bytes.
const FRAME_METHOD: i32 = 2;

const HAS_ICC: u8 = 0x20;
const HAS_ALPHA: u8 = 0x10;
const HAS_EXIF: u8 = 0x08;
const HAS_XMP: u8 = 0x04;

/// The file of `raster`, which is 8 bit RGB or RGBA.
pub(super) fn encode(
    picture: &Picture,
    raster: &Raster,
    quality: Quality,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, Failure> {
    let plain = compress(raster, level(quality), METHOD, cancel)?;
    let icc = icc_of(&picture.profile);
    let (exif, xmp) = (picture.exif.as_deref(), picture.xmp.as_deref());
    if icc.is_none() && exif.is_none() && xmp.is_none() {
        return Ok(plain);
    }
    let size = (raster.width, raster.height);
    contain(
        &plain,
        size,
        raster.channels == 4,
        icc.as_deref(),
        exif,
        xmp,
    )
    .ok_or_else(|| Failure::Tool("libwebp wrote a file that cannot be followed".into()))
}

/// Asked by libwebp as it goes: 0 ends the encode.
#[allow(unsafe_code)]
unsafe extern "C" fn keep_on(_percent: i32, picture: *const libwebp_sys::WebPPicture) -> i32 {
    // SAFETY: `user_data` is the flag `compress` borrows for the whole encode.
    let cancel = unsafe { &*(*picture).user_data.cast::<AtomicBool>() };
    i32::from(!cancel.load(Ordering::Relaxed))
}

/// How much libwebp holds back on what it writes of each block in the first part of the file, which
/// has no room for more than 512 KB: past that it starts again, holding back more, and a detailed
/// picture of 24 megapixels or more took 3 to 5 times longer. These keep detailed pictures in one
/// pass at every level; the least that does costs the least quality, and up to 17 megapixels none is
/// needed.
fn partition_limit(width: u32, height: u32) -> i32 {
    let megapixels = u64::from(width) * u64::from(height) / 1_000_000;
    match megapixels {
        0..17 => 0,
        17..26 => 55,
        26..45 => 60,
        _ => 70,
    }
}

#[allow(unsafe_code)]
fn compress(
    raster: &Raster,
    quality: f32,
    method: i32,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, Failure> {
    use libwebp_sys as w;
    let version = || Failure::Tool("libwebp of another version".into());
    let mut config = w::WebPConfig::new().map_err(|()| version())?;
    config.quality = quality;
    config.method = method;
    config.thread_level = 0;
    config.partition_limit = partition_limit(raster.width, raster.height);
    let mut picture = w::WebPPicture::new().map_err(|()| version())?;
    picture.width = raster.width as i32;
    picture.height = raster.height as i32;
    let data = raster.bytes();
    let stride = (raster.width as usize * raster.channels) as i32;
    // SAFETY: the writer, the flag and the pixels outlive the encode, the pixel buffer holds
    // `height` rows of `stride` bytes, and both libwebp allocations are freed once.
    unsafe {
        let mut writer = std::mem::zeroed::<w::WebPMemoryWriter>();
        w::WebPMemoryWriterInit(&mut writer);
        picture.writer = Some(w::WebPMemoryWrite);
        picture.custom_ptr = (&raw mut writer).cast();
        picture.progress_hook = Some(keep_on);
        picture.user_data = std::ptr::from_ref(cancel).cast_mut().cast::<c_void>();
        let imported = if raster.channels == 4 {
            w::WebPPictureImportRGBA(&mut picture, data.as_ptr(), stride)
        } else {
            w::WebPPictureImportRGB(&mut picture, data.as_ptr(), stride)
        };
        let done = imported != 0 && w::WebPEncode(&config, &mut picture) != 0;
        let out = done.then(|| std::slice::from_raw_parts(writer.mem, writer.size).to_vec());
        let error = picture.error_code;
        w::WebPPictureFree(&mut picture);
        w::WebPMemoryWriterClear(&mut writer);
        out.ok_or_else(|| {
            if cancel.load(Ordering::Relaxed) {
                Failure::Cancelled
            } else {
                Failure::Tool(format!("libwebp: {error:?}"))
            }
        })
    }
}

fn chunk(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(name);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    // A chunk of odd length is followed by a zero.
    if data.len() % 2 == 1 {
        out.push(0);
    }
}

/// The chunks of the file `plain` that hold its picture.
fn picture_chunks(plain: &[u8]) -> Option<Vec<u8>> {
    let mut pictures = Vec::new();
    let mut rest = plain.get(12..)?;
    while let Some(head) = rest.get(..8) {
        let len = u32::from_le_bytes(head[4..].try_into().ok()?) as usize;
        let data = rest.get(8..8 + len)?;
        let name: &[u8; 4] = head[..4].try_into().ok()?;
        if name != b"VP8X" {
            chunk(&mut pictures, name, data);
        }
        rest = rest.get(8 + len + len % 2..).unwrap_or_default();
    }
    Some(pictures)
}

/// The picture of one frame of an animation, RGBA of 8 bits: the chunks that go in it.
pub(in crate::image::export) fn frame(
    (width, height): (u32, u32),
    rgba: Vec<u8>,
    quality: Quality,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, Failure> {
    let mut raster = Raster {
        width,
        height,
        channels: 4,
        data: Cow::Owned(Samples::Eight(rgba)),
    };
    raster.fill_hidden(cancel)?;
    let plain = compress(&raster, level(quality), FRAME_METHOD, cancel)?;
    picture_chunks(&plain)
        .ok_or_else(|| Failure::Tool("libwebp wrote a file that cannot be followed".into()))
}

fn level(quality: Quality) -> f32 {
    match quality {
        Quality::High => 90.0,
        Quality::Medium => 80.0,
        Quality::Small => 65.0,
    }
}

/// The extended file of the simple one `plain`: its picture chunks between the profile and the
/// metadata.
fn contain(
    plain: &[u8],
    (width, height): (u32, u32),
    alpha: bool,
    icc: Option<&[u8]>,
    exif: Option<&[u8]>,
    xmp: Option<&[u8]>,
) -> Option<Vec<u8>> {
    let pictures = picture_chunks(plain)?;
    let mut flags = 0;
    for (there, flag) in [
        (icc.is_some(), HAS_ICC),
        (alpha, HAS_ALPHA),
        (exif.is_some(), HAS_EXIF),
        (xmp.is_some(), HAS_XMP),
    ] {
        if there {
            flags |= flag;
        }
    }
    let mut head = vec![flags, 0, 0, 0];
    head.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
    head.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
    let mut body = b"WEBP".to_vec();
    chunk(&mut body, b"VP8X", &head);
    if let Some(icc) = icc {
        chunk(&mut body, b"ICCP", icc);
    }
    body.extend_from_slice(&pictures);
    if let Some(exif) = exif {
        chunk(&mut body, b"EXIF", exif);
    }
    if let Some(xmp) = xmp {
        chunk(&mut body, b"XMP ", xmp);
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&u32::try_from(body.len()).ok()?.to_le_bytes());
    out.extend_from_slice(&body);
    Some(out)
}
