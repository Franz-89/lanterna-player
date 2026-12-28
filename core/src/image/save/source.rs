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
use std::sync::atomic::{AtomicBool, Ordering};

use super::Dropped;
use super::alpha;
use super::extras::Extras;
use super::integrity::{all_scans_begin, jpeg_is_complete};
use super::jpeg_in;
use super::orient::upright;
use super::png_in;
use super::policy::Facts;
use super::profile::{self, Followed, Profile};
use crate::engine::mpv::MpvLib;
use crate::error::{CoreError, Result};
use crate::image::Sniffed;
use crate::image::convert::{MAX_SOURCE_BYTES, check_dimensions, check_file_size};
use crate::image::decoder::{self, Decoder, Which};
use crate::image::edit::{ColorSpace, PixelBuf, Samples, grey_levels};
use crate::image::format::ImageFormat;
use crate::image::meta;
use crate::image::orientation::{find_tiff_orientation, swaps_sides};
use crate::image::prepare;

pub(super) mod containers;
mod tiff_in;
mod webp_in;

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
    /// Whether `space` is what `profile` says ([`Followed::followed`]).
    pub(in crate::image) followed: bool,
    /// What the file says of its colours was left out.
    pub(in crate::image) profile_lost: bool,
}

/// The pixels of a file with the colour space and the description to write for them.
struct Coloured {
    pixels: PixelBuf,
    space: ColorSpace,
    profile: Profile,
    followed: bool,
    lost: bool,
}

/// What `icc` or `cicp` make of `pixels`. When `converting`, only HDR refuses the file: those of a
/// grey profile are brought to sRGB, and one that cannot be read, or is on a picture that is not
/// grey, is left out.
fn described(
    pixels: PixelBuf,
    icc: Option<Vec<u8>>,
    cicp: Option<[u8; 4]>,
    converting: bool,
) -> Result<Coloured> {
    if !converting {
        let (space, profile) = profile::classify(icc, cicp)?;
        return Ok(Coloured {
            pixels,
            space,
            profile,
            followed: true,
            lost: false,
        });
    }
    if let Some(icc) = &icc {
        let levels = match pixels.samples() {
            Samples::Eight(_) => 1 << 8,
            Samples::Sixteen(_) => 1 << 16,
        };
        if let Some(table) = grey_levels(icc, levels) {
            let (pixels, lost) = match table {
                Ok(table) if is_grey(&pixels) => (mapped(pixels, &table)?, false),
                _ => (pixels, true),
            };
            return Ok(Coloured {
                pixels,
                space: ColorSpace::srgb(),
                profile: Profile::None,
                followed: true,
                lost,
            });
        }
    }
    let Followed {
        space,
        profile,
        followed,
        lost,
    } = profile::follow(icc, cicp)?;
    Ok(Coloured {
        pixels,
        space,
        profile,
        followed,
        lost,
    })
}

fn is_grey(pixels: &PixelBuf) -> bool {
    let channels = pixels.channels();
    match pixels.samples() {
        Samples::Eight(v) => v
            .chunks_exact(channels)
            .all(|p| p[0] == p[1] && p[1] == p[2]),
        Samples::Sixteen(v) => v
            .chunks_exact(channels)
            .all(|p| p[0] == p[1] && p[1] == p[2]),
    }
}

/// The colours of `pixels` through `table`, which has one entry for each level of their samples.
fn mapped(pixels: PixelBuf, table: &[u16]) -> Result<PixelBuf> {
    let (width, height, channels) = (pixels.width(), pixels.height(), pixels.channels());
    let mut samples = pixels.into_samples();
    match &mut samples {
        Samples::Eight(v) => {
            for pixel in v.chunks_exact_mut(channels) {
                pixel[..3]
                    .iter_mut()
                    .for_each(|c| *c = table[usize::from(*c)] as u8);
            }
        }
        Samples::Sixteen(v) => {
            for pixel in v.chunks_exact_mut(channels) {
                pixel[..3]
                    .iter_mut()
                    .for_each(|c| *c = table[usize::from(*c)]);
            }
        }
    }
    PixelBuf::new(width, height, channels, samples)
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
    /// The picture is read to be converted, not edited: one with a grey profile is brought to sRGB,
    /// not refused, and what libmpv gives black without a word is read here or refused.
    pub(in crate::image) converting: bool,
}

/// Reads the picture of `path`, whose content `facts` describes.
pub(in crate::image) fn read(path: &Path, facts: &Facts, env: &Env) -> Result<Source> {
    let format = facts.sniffed.format;
    let mut source = match format {
        ImageFormat::Jpeg => read_jpeg(path, env),
        ImageFormat::Png => read_png(path, env),
        format if format.needs_conversion() => read_converted(path, facts, env),
        _ => match read_black_tiff(path, &facts.sniffed, env) {
            Some(read) => read,
            None => read_with_mpv(path, &facts.sniffed, env),
        },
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

/// A still WebP decoded by libwebp, which `export` reads this way: it takes half the time of
/// libmpv and gives the same colours. `None` for an animation and for one libwebp does not
/// decode, which are read as [`read`] does.
pub(in crate::image) fn read_still_webp(
    path: &Path,
    facts: &Facts,
    env: &Env,
) -> Option<Result<Source>> {
    if facts.sniffed.animated || check_file_size(path, MAX_SOURCE_BYTES).is_err() {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    let pixels = webp_in::decode(&data)?;
    drop(data);
    Some(webp_source(path, pixels, facts, env))
}

fn webp_source(path: &Path, pixels: PixelBuf, facts: &Facts, env: &Env) -> Result<Source> {
    if env.cancel.load(Ordering::Relaxed) {
        return Err(CoreError::Cancelled);
    }
    let (icc, left_out) = containers::icc_profile(path, ImageFormat::Webp);
    let Coloured {
        pixels,
        space,
        profile,
        followed,
        lost: profile_lost,
    } = described(pixels, icc, None, env.converting)?;
    Ok(Source {
        pixels: upright(pixels, facts.sniffed.orientation)?,
        space,
        profile,
        exif: meta::read_exif_tiff(path),
        extras: Extras::default(),
        text_lost: None,
        followed,
        profile_lost: profile_lost || left_out,
    })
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

fn read_png(path: &Path, env: &Env) -> Result<Source> {
    check_file_size(path, MAX_SOURCE_BYTES)?;
    let decoded = if env.converting {
        png_in::read_ended(path)?
    } else {
        png_in::read(path)?
    };
    let Coloured {
        pixels,
        space,
        profile,
        followed,
        lost: profile_lost,
    } = described(decoded.pixels, decoded.icc, decoded.cicp, env.converting)?;
    let profile_lost = profile_lost || env.converting && decoded.other_colours;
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
    if swaps_sides(orientation)
        && let Some(dims) = extras.png.pixel_dims.as_mut()
    {
        std::mem::swap(&mut dims.xppu, &mut dims.yppu);
    }
    Ok(Source {
        pixels: upright(pixels, orientation)?,
        space,
        profile,
        exif: decoded.exif,
        extras,
        text_lost: None,
        followed,
        profile_lost,
    })
}

fn read_jpeg(path: &Path, env: &Env) -> Result<Source> {
    check_file_size(path, MAX_SOURCE_BYTES)?;
    let mut data = std::fs::read(path)?;
    if env.whole && !jpeg_is_complete(&data) && !end_jpeg(&mut data) {
        return Err(CoreError::Io("the file is cut short".into()));
    }
    let mut headers = if env.converting {
        jpeg_in::tolerant_headers(&data)?
    } else {
        jpeg_in::headers(&data)?
    };
    check_dimensions(headers.width, headers.height)?;
    if !matches!(headers.components, 1 | 3) {
        return Err(CoreError::Unsupported(
            "a JPEG with four colour components (CMYK) cannot be edited".into(),
        ));
    }
    let icc = headers.icc.take();
    let icc_damaged = headers.icc_damaged;
    let extras = Extras::of_jpeg(&mut headers);
    let decoded = decode_jpeg(&data)?;
    drop(data);
    let (width, height) = (decoded.width(), decoded.height());
    let rgb = decoded.into_rgb8().into_raw();
    let pixels = PixelBuf::new(width, height, 3, Samples::Eight(rgb))?;
    let Coloured {
        pixels,
        space,
        profile,
        followed,
        lost: profile_lost,
    } = described(pixels, icc, None, env.converting)?;
    let profile_lost = profile_lost || icc_damaged;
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
        followed,
        profile_lost,
    })
}

/// The picture of a JPEG, whose decoder may panic.
fn decode_jpeg(data: &[u8]) -> Result<image::DynamicImage> {
    catch_unwind(AssertUnwindSafe(|| {
        let mut reader =
            image::ImageReader::with_format(Cursor::new(data), image::ImageFormat::Jpeg);
        reader.limits(image::Limits::no_limits());
        reader.decode()
    }))
    .map_err(|_| CoreError::Io("the JPEG decoder panicked".into()))?
    .map_err(|e| CoreError::Io(format!("JPEG: {e}")))
}

/// Adds to the JPEG `data`, which has no end, what a decoder reads there: zeros, and the mark.
/// Returns whether its scans are whole. What a decoder is given in their place does not then
/// change the picture; where some of them is missing, it does.
fn end_jpeg(data: &mut Vec<u8>) -> bool {
    // Between two scans of a progressive JPEG nothing is cut: what is there is only coarser.
    if !all_scans_begin(data) {
        return false;
    }
    let len = data.len();
    let mut sum_with = |filler: [u8; 2]| {
        data.truncate(len);
        data.extend(filler.repeat(64));
        data.extend([0xFF, 0xD9]);
        let decoded = decode_jpeg(data).ok()?;
        let mut sum = flate2::Crc::new();
        sum.update(decoded.as_bytes());
        Some(sum.sum())
    };
    // Ones, whose bytes are stuffed, then zeros.
    let ones = sum_with([0xFF, 0]);
    ones.is_some() && ones == sum_with([0, 0])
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
        read_jpeg(&prepared.file, env)
    } else {
        read_png(&prepared.file, env)
    }
}

/// The code points libmpv gives, less what it makes up: a TIFF has none, and the gamma 2.2 put on a
/// grey one is a guess, taken for the sRGB curve as for every file that says nothing. Primaries stay.
fn said_by_the_file(format: ImageFormat, mut cicp: [u8; 4]) -> [u8; 4] {
    if format == ImageFormat::Tiff && cicp[1] == 4 {
        cicp[1] = 13;
    }
    cicp
}

/// The colours of the TIFF at `path` as straight ones, when it says that they are stored multiplied
/// by the alpha: a decoder gives them as they are.
fn straight(path: &Path, pixels: PixelBuf) -> Result<PixelBuf> {
    let extra = containers::tiff_numbers(path, [338]);
    if pixels.channels() != 4 || !matches!(extra, Some((_, [Some(1)]))) {
        return Ok(pixels);
    }
    fn divide<T: Copy + Into<u32> + TryFrom<u32>>(samples: &mut [T], most: T) {
        for pixel in samples.as_chunks_mut::<4>().0 {
            let alpha: u32 = pixel[3].into();
            if alpha == 0 {
                continue;
            }
            for c in &mut pixel[..3] {
                let whole = (u64::from((*c).into()) * u64::from(most.into())
                    + u64::from(alpha / 2))
                    / u64::from(alpha);
                *c = u32::try_from(whole)
                    .ok()
                    .and_then(|v| T::try_from(v).ok())
                    .unwrap_or(most);
            }
        }
    }
    let (width, height) = (pixels.width(), pixels.height());
    let mut samples = pixels.into_samples();
    match &mut samples {
        Samples::Eight(v) => divide(v, u8::MAX),
        Samples::Sixteen(v) => divide(v, u16::MAX),
    }
    PixelBuf::new(width, height, 4, samples)
}

/// A TIFF that libmpv would give black, for a conversion; `None` for any other picture.
fn read_black_tiff(path: &Path, sniffed: &Sniffed, env: &Env) -> Option<Result<Source>> {
    if !env.converting || sniffed.format != ImageFormat::Tiff {
        return None;
    }
    let pixels = tiff_in::read(path, env.cancel)?;
    Some(pixels.and_then(|pixels| {
        let pixels = straight(path, pixels)?;
        let (icc, left_out) = containers::icc_profile(path, ImageFormat::Tiff);
        let Coloured {
            pixels,
            space,
            profile,
            followed,
            lost: profile_lost,
        } = described(pixels, icc, None, env.converting)?;
        Ok(Source {
            pixels: upright(pixels, sniffed.orientation)?,
            space,
            profile,
            exif: None,
            extras: Extras::default(),
            text_lost: None,
            followed,
            profile_lost: profile_lost || left_out,
        })
    }))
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
    let mut extras = Extras::default();
    let decoded = match env.kept {
        // The editor: a plane that cannot be read is told of, and the picture is saved without it.
        None => decoder::decode(
            lib,
            path,
            sniffed,
            Which::Main,
            true,
            env.cache_dir,
            env.cancel,
        )
        .and_then(|mut decoded| {
            let pixels = &mut decoded.pixels;
            match alpha::join_alone(lib, env.cache_dir, path, sniffed, env.cancel, pixels) {
                Ok(()) => {}
                Err(CoreError::Cancelled) => return Err(CoreError::Cancelled),
                Err(e) => {
                    log::warn!("cannot read the transparency of the picture: {e}");
                    extras.lost.push(Dropped::Transparency);
                }
            }
            Ok(decoded)
        }),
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
    let (icc, left_out) = containers::icc_profile(path, format);
    let cicp = decoded.cicp.map(|cicp| said_by_the_file(format, cicp));
    let pixels = if env.converting && format == ImageFormat::Tiff {
        straight(path, decoded.pixels)?
    } else {
        decoded.pixels
    };
    let Coloured {
        pixels,
        space,
        profile,
        followed,
        lost: profile_lost,
    } = described(pixels, icc, cicp, env.converting)?;
    Ok(Source {
        pixels,
        space,
        profile,
        exif: meta::read_exif_tiff(path),
        extras,
        text_lost: None,
        followed,
        profile_lost: profile_lost || left_out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_made_up_gamma_of_a_tiff_is_dropped() {
        let p3 = said_by_the_file(ImageFormat::Tiff, [12, 4, 0, 1]);
        assert_eq!(p3, [12, 13, 0, 1]);
        // Wide primaries that cannot be followed stay, and refuse the file.
        let wide = said_by_the_file(ImageFormat::Tiff, [9, 4, 0, 1]);
        assert_eq!(wide, [9, 13, 0, 1]);
        assert!(profile::classify(None, Some(wide)).is_err());
        // The gamma of another format is its own word.
        let png = said_by_the_file(ImageFormat::Png, [1, 4, 0, 1]);
        assert_eq!(png, [1, 4, 0, 1]);
    }
}
