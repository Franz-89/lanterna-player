//! The picture to edit at full resolution and upright, with its colour space and what the file
//! says about itself.
//!
//! - JPEG and PNG are decoded here (PNG at 8 or 16 bits).
//! - JPEG XL, SVG, ICO, JPEG XR and camera files go through the converters that make the picture
//!   the viewer shows (a camera file is developed when it embeds only a preview).
//! - The rest, which only libmpv decodes, is decoded by a headless libmpv exactly as the viewer
//!   does, at its own size. The decoder gives the numbers of the file with no colour management;
//!   the profile comes from the container.

use std::cell::RefCell;
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::Dropped;
use super::alpha;
use super::extras::Extras;
use super::integrity::jpeg_is_complete;
use super::jpeg_in;
use super::orient::upright;
use super::png_in;
use super::policy::Facts;
use super::profile::{self, Profile};
use crate::engine::mpv::MpvLib;
use crate::error::{CoreError, Result};
use crate::image::Sniffed;
use crate::image::convert::{MAX_SOURCE_BYTES, check_dimensions, check_file_size};
use crate::image::decoder::{self, Decoder, Which};
use crate::image::edit::{ColorSpace, PixelBuf, Samples};
use crate::image::format::ImageFormat;
use crate::image::meta;
use crate::image::orientation::find_tiff_orientation;
use crate::image::prepare;

pub(super) mod containers;

/// The picture and what travels with it.
pub(in crate::image) struct Source {
    pub(in crate::image) pixels: PixelBuf,
    pub(in crate::image) space: ColorSpace,
    pub(in crate::image) profile: Profile,
    /// The TIFF payload of the EXIF block of the file.
    pub(in crate::image) exif: Option<Vec<u8>>,
    /// The captions, comments and texts of the file.
    pub(in crate::image) extras: Extras,
    /// A text of the user is in the file but not in `exif`.
    pub(in crate::image) text_lost: Option<Dropped>,
}

/// Where the work needs to go for the formats that are converted or decoded by libmpv.
pub(in crate::image) struct Env<'a> {
    pub(in crate::image) cache_dir: &'a Path,
    pub(in crate::image) mpv: Option<&'a Arc<MpvLib>>,
    pub(in crate::image) cancel: &'a AtomicBool,
    /// Where a libmpv is kept from one picture to the next, started when the first one needs it;
    /// without it each picture has its own.
    pub(in crate::image) kept: Option<&'a RefCell<Option<Decoder>>>,
    /// A JPEG that is cut short is an error, not read as far as it goes.
    pub(in crate::image) whole: bool,
}

/// Reads the picture of `path`, whose content `facts` describes.
pub(in crate::image) fn read(path: &Path, facts: &Facts, env: &Env) -> Result<Source> {
    let format = facts.sniffed.format;
    let mut source = match format {
        ImageFormat::Jpeg => read_jpeg(path, env.whole),
        ImageFormat::Png => read_png(path),
        format if format.needs_conversion() => read_converted(path, facts, env),
        _ => read_with_mpv(path, &facts.sniffed, env),
    }?;
    // The EXIF of these is the file itself or lies in a box, and what a converter or libmpv made
    // from them does not carry it.
    if is_shooting_only(format)
        && let Some(shooting) = meta::read_shooting(path)
    {
        source.exif = Some(shooting.block);
        source.text_lost = shooting.text_left_out.then_some(Dropped::Exif);
    }
    Ok(source)
}

/// The EXIF block `read` would find for the picture of `path` without decoding it, and what the
/// readers of the file already know is left out.
pub(in crate::image) fn light_exif(path: &Path, facts: &Facts) -> (Option<Vec<u8>>, Vec<Dropped>) {
    let format = facts.sniffed.format;
    if is_shooting_only(format) {
        return match meta::read_shooting(path) {
            Some(s) => (
                Some(s.block),
                s.text_left_out
                    .then_some(Dropped::Exif)
                    .into_iter()
                    .collect(),
            ),
            None => (None, Vec::new()),
        };
    }
    if format.needs_conversion() {
        return (None, Vec::new());
    }
    (meta::read_exif_tiff(path), Vec::new())
}

/// What the header segments of the JPEG at `path` say is left out.
pub(super) fn light_extras(path: &Path) -> Vec<Dropped> {
    let Ok(data) = check_file_size(path, MAX_SOURCE_BYTES).and_then(|_| Ok(std::fs::read(path)?))
    else {
        return Vec::new();
    };
    match jpeg_in::headers(&data) {
        Ok(mut headers) => Extras::of_jpeg(&mut headers).lost,
        Err(_) => Vec::new(),
    }
}

/// The formats whose EXIF is the file itself or lies in a box, so that a block of its own is built.
fn is_shooting_only(format: ImageFormat) -> bool {
    matches!(
        format,
        ImageFormat::Raw
            | ImageFormat::Tiff
            | ImageFormat::JpegXl
            | ImageFormat::JpegXr
            | ImageFormat::Jpeg2000
    )
}

fn read_png(path: &Path) -> Result<Source> {
    check_file_size(path, MAX_SOURCE_BYTES)?;
    let decoded = png_in::read(path)?;
    let (space, profile) = profile::classify(decoded.icc, decoded.cicp)?;
    let orientation = decoded
        .exif
        .as_deref()
        .and_then(find_tiff_orientation)
        .unwrap_or(1);
    let mut extras = Extras {
        png: decoded.ancillary,
        ..Extras::default()
    };
    if decoded.text_lost {
        extras.lost.push(Dropped::Comments);
    }
    // The physical size turns with the picture.
    if orientation >= 5
        && let Some(dims) = extras.png.pixel_dims.as_mut()
    {
        std::mem::swap(&mut dims.xppu, &mut dims.yppu);
    }
    Ok(Source {
        pixels: upright(decoded.pixels, orientation)?,
        space,
        profile,
        exif: decoded.exif,
        extras,
        text_lost: None,
    })
}

fn read_jpeg(path: &Path, whole: bool) -> Result<Source> {
    check_file_size(path, MAX_SOURCE_BYTES)?;
    let data = std::fs::read(path)?;
    if whole && !jpeg_is_complete(&data) {
        return Err(CoreError::Io("the file is cut short".into()));
    }
    let mut headers = jpeg_in::headers(&data)?;
    check_dimensions(headers.width, headers.height)?;
    if !matches!(headers.components, 1 | 3) {
        return Err(CoreError::Unsupported(
            "a JPEG with four colour components (CMYK) cannot be edited".into(),
        ));
    }
    let (space, profile) = profile::classify(headers.icc.take(), None)?;
    let extras = Extras::of_jpeg(&mut headers);
    let decoded = catch_unwind(AssertUnwindSafe(|| {
        let mut reader =
            image::ImageReader::with_format(Cursor::new(&data), image::ImageFormat::Jpeg);
        reader.limits(image::Limits::no_limits());
        reader.decode()
    }))
    .map_err(|_| CoreError::Io("the JPEG decoder panicked".into()))?
    .map_err(|e| CoreError::Io(format!("JPEG: {e}")))?;
    drop(data);
    let (width, height) = (decoded.width(), decoded.height());
    let rgb = decoded.into_rgb8().into_raw();
    let pixels = PixelBuf::new(width, height, 3, Samples::Eight(rgb))?;
    let orientation = headers
        .exif
        .as_deref()
        .and_then(find_tiff_orientation)
        .unwrap_or(1);
    Ok(Source {
        pixels: upright(pixels, orientation)?,
        space,
        profile,
        exif: headers.exif,
        extras,
        text_lost: None,
    })
}

/// The picture a converter made: a PNG or a JPEG in the cache.
fn read_converted(path: &Path, facts: &Facts, env: &Env) -> Result<Source> {
    let mut prepared = prepare::prepare(path, facts.sniffed, env.cache_dir)?;
    if facts.sniffed.format == ImageFormat::Raw && prepared.sensor.is_some() {
        prepared = prepare::prepare_developed(path, facts.sniffed, env.cache_dir)?;
    }
    let magic = {
        use std::io::Read;
        let mut head = [0u8; 2];
        std::fs::File::open(&prepared.file)?.read_exact(&mut head)?;
        head
    };
    if magic == [0xFF, 0xD8] {
        read_jpeg(&prepared.file, env.whole)
    } else {
        read_png(&prepared.file)
    }
}

fn read_with_mpv(path: &Path, sniffed: &Sniffed, env: &Env) -> Result<Source> {
    let format = sniffed.format;
    let lib = env.mpv.ok_or_else(|| {
        CoreError::Unsupported(format!(
            "a {} picture is decoded by libmpv, which is not available",
            format.display_name()
        ))
    })?;
    check_file_size(path, MAX_SOURCE_BYTES)?;
    std::fs::create_dir_all(env.cache_dir)?;
    let decoded = match env.kept {
        None => decoder::decode(
            lib,
            path,
            sniffed,
            Which::Main,
            true,
            env.cache_dir,
            env.cancel,
        ),
        Some(kept) => {
            let mut kept = kept.borrow_mut();
            let mut decoder = match kept.take() {
                Some(decoder) => decoder,
                None => Decoder::start(lib, env.cache_dir)?,
            };
            let decoded = decoder
                .decode(path, sniffed, env.cancel)
                .and_then(|mut decoded| {
                    let pixels = &mut decoded.pixels;
                    alpha::join(&mut decoder, path, sniffed, env.cancel, pixels)?;
                    Ok(decoded)
                });
            // One that failed may still hold a picture half decoded: the next starts anew.
            if decoded.is_ok() {
                *kept = Some(decoder);
            }
            decoded
        }
    }?;
    check_dimensions(decoded.pixels.width(), decoded.pixels.height())?;
    let icc = containers::icc_profile(path, format);
    // A TIFF has no code points: the gamma 2.2 libmpv puts on a grey one is its own guess, and
    // the file says nothing, which is read as sRGB like every other.
    let cicp = decoded
        .cicp
        .filter(|cicp| !(format == ImageFormat::Tiff && cicp[1] == 4));
    let (space, profile) = profile::classify(icc, cicp)?;
    Ok(Source {
        pixels: decoded.pixels,
        space,
        profile,
        exif: meta::read_exif_tiff(path),
        extras: Extras::default(),
        text_lost: None,
    })
}
