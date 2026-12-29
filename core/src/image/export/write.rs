//! A picture written as a file of the chosen format, on the calling thread. The pixels are made
//! what the format takes (its depth, grey or colour, white under what it cannot show through, sRGB
//! when it has no profile), the metadata it holds goes with them, and what does not is told.

use std::borrow::Cow;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::convert::{Capabilities, Choice, Failure, Format, Loss, Quality, Refusal};
use crate::error::CoreError;
use crate::image::convert::png_out::{Ancillary, ColorProfile, PngSpec, PngWriter};
use crate::image::edit::{ColorSpace, Samples, Transfer};
use crate::image::save::{
    MAX_JPEG_EXIF, MAX_XMP, Metadata, Profile, icc_of, insert_segments, round_to_eight,
};

use super::Picture;
use super::metadata::{self, Held, keeps_sixteen, losses, pixels_per_metre};
use super::read::no_room;

mod avif;
mod gif;
mod tiff;
mod webp;

#[cfg(test)]
mod tests;

pub(super) use gif::{Indexed, index, lzw};
pub(super) use webp::frame as webp_frame;

/// What the writers need besides the picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Encoders {
    /// An `ffmpeg` that has SVT-AV1, which writes AVIF; without one `ravif` does, which is slower
    /// and stops at 24 megapixels.
    svt_av1: Option<PathBuf>,
}

impl Encoders {
    /// What `ffmpeg`, whose `capabilities` were asked, does for the writers.
    pub(crate) fn of(ffmpeg: &Path, capabilities: &Capabilities) -> Self {
        Encoders {
            svt_av1: capabilities
                .has_encoder("libsvtav1")
                .then(|| ffmpeg.to_path_buf()),
        }
    }

    /// Whether an AVIF of this size goes through `ffmpeg`.
    pub(crate) fn takes_svt(&self, size: (u32, u32)) -> bool {
        self.svt_av1.is_some() && avif::svt_takes(size)
    }

    /// As [`of`](Self::of), asking `ffmpeg` now. It waits for the program.
    pub(crate) fn probe(ffmpeg: Option<&Path>) -> Self {
        ffmpeg
            .map(|ffmpeg| Self::of(ffmpeg, &Capabilities::probe(ffmpeg)))
            .unwrap_or_default()
    }
}

/// The longest side of a WebP.
pub(super) const MOST_WEBP_SIDE: u32 = 16_383;
/// The longest side of a file that says its size in 16 bits: JPEG, GIF and TGA.
pub(super) const MOST_SIDE: u32 = 65_535;

/// Whether a file of `format` can hold a picture of this size.
pub(crate) fn fits(
    format: Format,
    (width, height): (u32, u32),
    encoders: &Encoders,
) -> Result<(), Refusal> {
    let holds = match format {
        Format::WebP => width.max(height) <= MOST_WEBP_SIDE,
        Format::Jpg | Format::Gif | Format::Tga => width.max(height) <= MOST_SIDE,
        Format::Avif => avif::fits((width, height), encoders),
        _ => true,
    };
    if holds {
        Ok(())
    } else {
        Err(Refusal::TooLarge)
    }
}

/// Writes `picture` to the file `to`, which is replaced, and says what of the source is not in it.
/// After an error `to` is not to be used.
pub(crate) fn write(
    picture: &Picture,
    choice: Choice,
    encoders: &Encoders,
    to: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<Loss>, Failure> {
    let format = choice.format;
    let quality = choice.quality;
    let size = (picture.pixels.width(), picture.pixels.height());
    fits(format, size, encoders).map_err(Failure::Refused)?;
    running(cancel)?;
    let transparent = !picture.opaque();
    let mut flattened = false;
    let mut colours = false;
    match format {
        Format::Jpg => {
            flattened = transparent;
            put(to, &jpeg(picture, quality, cancel)?)?;
        }
        Format::Png => png(picture, to, cancel)?,
        Format::WebP => {
            let mut raster = Raster::of(picture, Want::default(), cancel)?;
            raster.fill_hidden(cancel)?;
            put(to, &webp::encode(picture, &raster, quality, cancel)?)?;
        }
        Format::Avif => put(to, &avif::encode(picture, quality, encoders, cancel)?)?,
        Format::Tiff => tiff::write(picture, to, cancel)?,
        Format::Bmp => {
            flattened = transparent;
            put(to, &bmp(picture, cancel)?)?;
        }
        Format::Tga | Format::Qoi => {
            let raster = Raster::of(picture, Want::srgb(), cancel)?;
            put(to, &plain(&raster, format)?)?;
        }
        Format::Gif => {
            let raster = Raster::of(picture, Want::srgb(), cancel)?;
            let gif = gif::encode(&raster, cancel)?;
            flattened = gif.partial_alpha;
            colours = gif.colours_lost;
            put(to, &gif.bytes)?;
        }
        _ => return Err(Failure::Refused(Refusal::NotOffered(format))),
    }
    running(cancel)?;
    let sixteen = matches!(picture.pixels.samples(), Samples::Sixteen(_));
    let mut lost = losses(
        &metadata::Source {
            dropped: &picture.lost,
            held: Held::of(picture),
            animated: picture.animated,
            flattened,
            shallower: (picture.sixteen || sixteen) && !(keeps_sixteen(format) && sixteen),
            unmanaged: picture.profile_lost
                || !picture.followed && !holds_profile(format, &picture.profile),
        },
        format,
    );
    if colours {
        lost.push(Loss::Colours);
    }
    if picture.unrolled && !metadata::holds_xmp(format) {
        lost.push(Loss::Spherical);
    }
    Ok(lost)
}

/// Whether a file of `format` says of its colours what `profile` does, also when it is not
/// followed here.
pub(super) fn holds_profile(format: Format, profile: &Profile) -> bool {
    match profile {
        Profile::None => true,
        Profile::Icc(_) => matches!(
            format,
            Format::Jpg | Format::Png | Format::WebP | Format::Tiff
        ),
        Profile::Cicp(_) => format == Format::Png,
    }
}

fn running(cancel: &AtomicBool) -> Result<(), Failure> {
    if cancel.load(Ordering::Relaxed) {
        Err(Failure::Cancelled)
    } else {
        Ok(())
    }
}

fn put(to: &Path, bytes: &[u8]) -> Result<(), Failure> {
    std::fs::write(to, bytes).map_err(Failure::from)
}

/// A reader or writer of an encoder that fails once the file is cancelled.
struct Watched<'a, T> {
    inner: T,
    cancel: &'a AtomicBool,
}

impl<T> Watched<'_, T> {
    fn check(&self) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            // Not `Interrupted`, which is tried again.
            Err(io::Error::other("cancelled"))
        } else {
            Ok(())
        }
    }
}

impl<T: io::Write> io::Write for Watched<'_, T> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.check()?;
        self.inner.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl<T: io::Read> io::Read for Watched<'_, T> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.check()?;
        self.inner.read(bytes)
    }
}

/// The failure of a writer that reports the system's error as text.
fn written(error: CoreError) -> Failure {
    let CoreError::Io(why) = error else {
        return Failure::Tool(error.to_string());
    };
    let code = why
        .rsplit_once("(os error ")
        .and_then(|(_, rest)| rest.split_once(')'))
        .and_then(|(code, _)| code.parse().ok());
    match code {
        _ if no_room(&why) => Failure::DiskFull,
        Some(code) => io::Error::from_raw_os_error(code).into(),
        None => Failure::Tool(why),
    }
}

/// What a format takes of the pixels. The default is 8 bit colour in the picture's own colour
/// space, with its transparency when it has any.
#[derive(Clone, Copy, Debug, Default)]
struct Want {
    /// 16 bit samples stay so.
    sixteen: bool,
    /// Transparency is laid over white.
    white: bool,
    /// The file says nothing of its colours, so they become sRGB.
    srgb: bool,
    /// A grey picture is written with one channel.
    grey: bool,
}

impl Want {
    fn srgb() -> Self {
        Want {
            srgb: true,
            ..Want::default()
        }
    }
}

/// Pixels as an encoder takes them: 1 (grey), 2 (grey and alpha), 3 or 4 channels.
struct Raster<'a> {
    width: u32,
    height: u32,
    channels: usize,
    data: Cow<'a, Samples>,
}

impl<'a> Raster<'a> {
    /// The pixels of `picture` as `want` asks; a cancel is seen at every row that is converted.
    fn of(picture: &'a Picture, want: Want, cancel: &AtomicBool) -> Result<Self, Failure> {
        let pixels = &picture.pixels;
        let (width, height, from) = (pixels.width(), pixels.height(), pixels.channels());
        let alpha = !want.white && !picture.opaque();
        let convert = want
            .srgb
            .then(|| ToSrgb::new(&picture.space, pixels.samples()))
            .flatten();
        let sixteen = want.sixteen && matches!(pixels.samples(), Samples::Sixteen(_));
        let grey = want.grey && picture.profile == Profile::None && is_grey(picture);
        let channels = if grey { 1 } else { 3 } + usize::from(alpha);
        let same_depth = sixteen || matches!(pixels.samples(), Samples::Eight(_));
        let flatten = want.white && !picture.opaque();
        if channels == from && same_depth && convert.is_none() && !flatten {
            return Ok(Raster {
                width,
                height,
                channels,
                data: Cow::Borrowed(pixels.samples()),
            });
        }
        let make = |px: [u16; 4]| {
            let [mut r, mut g, mut b, a] = px;
            if want.white && a != u16::MAX {
                [r, g, b] = [r, g, b].map(|c| over_white(c, a));
            }
            if let Some(convert) = &convert {
                [r, g, b] = convert.apply([r, g, b]);
            }
            let colours = if grey { 1 } else { 3 };
            ([r, g, b, a], colours)
        };
        let count = width as usize * height as usize * channels;
        let row = width as usize * from;
        let data = match pixels.samples() {
            Samples::Eight(v) => {
                let wide = |c: u8| u16::from(c) * 257;
                let mut out = Vec::with_capacity(count);
                for line in v.chunks_exact(row) {
                    running(cancel)?;
                    for p in line.chunks_exact(from) {
                        let a = if from == 4 { wide(p[3]) } else { u16::MAX };
                        let (px, colours) = make([wide(p[0]), wide(p[1]), wide(p[2]), a]);
                        out.extend(px[..colours].iter().map(|c| round_to_eight(*c)));
                        if alpha {
                            out.push(round_to_eight(px[3]));
                        }
                    }
                }
                Samples::Eight(out)
            }
            Samples::Sixteen(v) => {
                let pixel = |p: &[u16]| {
                    let a = if from == 4 { p[3] } else { u16::MAX };
                    make([p[0], p[1], p[2], a])
                };
                if sixteen {
                    let mut out = Vec::with_capacity(count);
                    for line in v.chunks_exact(row) {
                        running(cancel)?;
                        for p in line.chunks_exact(from) {
                            let (px, colours) = pixel(p);
                            out.extend_from_slice(&px[..colours]);
                            if alpha {
                                out.push(px[3]);
                            }
                        }
                    }
                    Samples::Sixteen(out)
                } else {
                    let mut out = Vec::with_capacity(count);
                    for line in v.chunks_exact(row) {
                        running(cancel)?;
                        for p in line.chunks_exact(from) {
                            let (px, colours) = pixel(p);
                            out.extend(px[..colours].iter().map(|c| round_to_eight(*c)));
                            if alpha {
                                out.push(round_to_eight(px[3]));
                            }
                        }
                    }
                    Samples::Eight(out)
                }
            }
        };
        Ok(Raster {
            width,
            height,
            channels,
            data: Cow::Owned(data),
        })
    }

    /// Gives each transparent pixel of 8 bit RGBA the colours of its visible neighbours: a format
    /// that shares colour between neighbours would let the hidden one show at the edges.
    fn fill_hidden(&mut self, cancel: &AtomicBool) -> Result<(), Failure> {
        running(cancel)?;
        if self.channels != 4 {
            return Ok(());
        }
        let colours = match self.data.as_ref() {
            Samples::Eight(data) if data.as_chunks::<4>().0.iter().any(|p| p[3] == 0) => data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| (p[3] > 0).then(|| [p[0], p[1], p[2]]))
                .collect(),
            _ => return Ok(()),
        };
        let filled = spread(colours, self.width as usize, cancel)?;
        // Copied only when the samples are those of the picture.
        if let Samples::Eight(data) = self.data.to_mut() {
            for (pixel, colour) in data.as_chunks_mut::<4>().0.iter_mut().zip(filled) {
                pixel[..3].copy_from_slice(&colour);
            }
        }
        Ok(())
    }

    /// The samples of a raster that was not asked for 16 bits.
    fn bytes(&self) -> &[u8] {
        match self.data.as_ref() {
            Samples::Eight(v) => v,
            Samples::Sixteen(_) => unreachable!("16 bit samples were not asked for"),
        }
    }
}

/// The colours of a picture `width` wide with every unknown one made up: the mean of the known ones
/// of its square of 2x2, else what the same gives for the picture at half the size.
fn spread(
    colours: Vec<Option<[u8; 3]>>,
    width: usize,
    cancel: &AtomicBool,
) -> Result<Vec<[u8; 3]>, Failure> {
    running(cancel)?;
    if colours.iter().all(Option::is_some) || colours.len() == 1 {
        return Ok(colours.into_iter().map(Option::unwrap_or_default).collect());
    }
    let height = colours.len() / width;
    let half = width.div_ceil(2);
    let mut sums = vec![([0u32; 3], 0u32); half * height.div_ceil(2)];
    for (i, colour) in colours.iter().enumerate() {
        if let Some(colour) = colour {
            let (sum, count) = &mut sums[i / width / 2 * half + i % width / 2];
            sum.iter_mut()
                .zip(colour)
                .for_each(|(sum, c)| *sum += u32::from(*c));
            *count += 1;
        }
    }
    let smaller = sums
        .into_iter()
        .map(|(sum, count)| (count > 0).then(|| sum.map(|sum| ((sum + count / 2) / count) as u8)));
    let smaller = spread(smaller.collect(), half, cancel)?;
    running(cancel)?;
    Ok(colours
        .into_iter()
        .enumerate()
        .map(|(i, colour)| colour.unwrap_or_else(|| smaller[i / width / 2 * half + i % width / 2]))
        .collect())
}

/// A colour of straight alpha `a` over white.
fn over_white(c: u16, a: u16) -> u16 {
    let (c, a, max) = (u64::from(c), u64::from(a), u64::from(u16::MAX));
    ((c * a + max * (max - a) + max / 2) / max) as u16
}

fn is_grey(picture: &Picture) -> bool {
    let channels = picture.pixels.channels();
    let grey = |p: &[u16]| p[0] == p[1] && p[1] == p[2];
    match picture.pixels.samples() {
        Samples::Eight(v) => v
            .chunks_exact(channels)
            .all(|p| p[0] == p[1] && p[1] == p[2]),
        Samples::Sixteen(v) => v.chunks_exact(channels).all(grey),
    }
}

/// Whether two colour spaces give the same numbers, within what profiles round.
fn same_space(a: &ColorSpace, b: &ColorSpace) -> bool {
    let (m, n) = (a.to_srgb(), b.to_srgb());
    a.transfer() == b.transfer()
        && m.iter()
            .flatten()
            .zip(n.iter().flatten())
            .all(|(x, y)| (x - y).abs() < 0.002)
}

/// The colours of one space turned into those of sRGB, through tables of linear light.
pub(super) struct ToSrgb {
    linear: Vec<f32>,
    matrix: [[f32; 3]; 3],
    encoded: Vec<u16>,
}

impl ToSrgb {
    /// `None` when the space is sRGB already.
    pub(super) fn new(space: &ColorSpace, samples: &Samples) -> Option<Self> {
        if same_space(space, &ColorSpace::srgb()) {
            return None;
        }
        let max = f32::from(u16::MAX);
        let levels = match samples {
            Samples::Eight(_) => u16::from(u8::MAX),
            Samples::Sixteen(_) => u16::MAX,
        };
        let linear = space.transfer().decode_table(levels);
        let encoded = (0..=u16::MAX)
            .map(|v| (Transfer::Srgb.encode(f32::from(v) / max) * max + 0.5) as u16)
            .collect();
        Some(Self {
            linear,
            matrix: space.to_srgb(),
            encoded,
        })
    }

    pub(super) fn apply(&self, rgb: [u16; 3]) -> [u16; 3] {
        // A source of 8 bits comes scaled to 16, and has a table of 256.
        let at = |v: u16| {
            if self.linear.len() == 256 {
                usize::from(v / 257)
            } else {
                usize::from(v)
            }
        };
        let light = rgb.map(|v| self.linear[at(v)]);
        self.matrix.map(|row| {
            let v = row[0] * light[0] + row[1] * light[1] + row[2] * light[2];
            self.encoded[(v.clamp(0.0, 1.0) * f32::from(u16::MAX) + 0.5) as usize]
        })
    }
}

/// The blocks of metadata no longer than `most`.
fn within(block: &Option<Vec<u8>>, most: usize) -> Option<&[u8]> {
    block.as_deref().filter(|block| block.len() <= most)
}

fn jpeg(picture: &Picture, quality: Quality, cancel: &AtomicBool) -> Result<Vec<u8>, Failure> {
    use jpeg_encoder::{ColorType, Encoder, PixelDensity, PixelDensityUnit, SamplingFactor};
    let raster = Raster::of(
        picture,
        Want {
            white: true,
            grey: true,
            ..Want::default()
        },
        cancel,
    )?;
    let (quality, sampling) = match quality {
        Quality::High => (92, SamplingFactor::F_1_1),
        Quality::Medium => (82, SamplingFactor::F_2_2),
        Quality::Small => (68, SamplingFactor::F_2_2),
    };
    running(cancel)?;
    let mut out = Vec::new();
    let watched = Watched {
        inner: &mut out,
        cancel,
    };
    let mut encoder = Encoder::new(watched, quality);
    encoder.set_sampling_factor(sampling);
    if let Some((x, y)) = pixels_per_metre(&picture.extras.png) {
        let inch = |v: u32| ((u64::from(v) * 254 + 5000) / 10_000).clamp(1, 65_535) as u16;
        encoder.set_density(PixelDensity {
            density: (inch(x), inch(y)),
            unit: PixelDensityUnit::Inches,
        });
    }
    let colour = match raster.channels {
        1 => ColorType::Luma,
        _ => ColorType::Rgb,
    };
    encoder
        .encode(
            raster.bytes(),
            raster.width as u16,
            raster.height as u16,
            colour,
        )
        .map_err(|e| {
            running(cancel)
                .err()
                .unwrap_or_else(|| Failure::Tool(format!("JPEG encoder: {e}")))
        })?;
    let icc = icc_of(&picture.profile);
    insert_segments(
        out,
        Metadata {
            exif: within(&picture.exif, MAX_JPEG_EXIF),
            icc: icc.as_deref(),
            xmp: within(&picture.xmp, MAX_XMP),
            iptc: picture.extras.iptc.as_deref(),
            comments: &picture.extras.comments,
        },
    )
    .map_err(|e| Failure::Tool(e.to_string()))
}

fn png(picture: &Picture, to: &Path, cancel: &AtomicBool) -> Result<(), Failure> {
    let raster = Raster::of(
        picture,
        Want {
            sixteen: true,
            grey: true,
            ..Want::default()
        },
        cancel,
    )?;
    let color = match raster.channels {
        1 => png::ColorType::Grayscale,
        2 => png::ColorType::GrayscaleAlpha,
        3 => png::ColorType::Rgb,
        _ => png::ColorType::Rgba,
    };
    let depth = match raster.data.as_ref() {
        Samples::Eight(_) => png::BitDepth::Eight,
        Samples::Sixteen(_) => png::BitDepth::Sixteen,
    };
    let profile = match &picture.profile {
        Profile::None => ColorProfile::None,
        Profile::Icc(icc) => ColorProfile::Icc(icc),
        Profile::Cicp(cicp) => ColorProfile::Cicp(*cicp),
    };
    let chunks = &picture.extras.png;
    let mut ancillary = Ancillary {
        latin1: chunks.latin1.clone(),
        compressed: chunks.compressed.clone(),
        international: chunks.international.clone(),
        pixel_dims: chunks.pixel_dims,
    };
    if let Some(xmp) = &picture.xmp {
        ancillary
            .international
            .push(png::text_metadata::ITXtChunk::new(
                "XML:com.adobe.xmp",
                String::from_utf8_lossy(xmp),
            ));
    }
    let spec = PngSpec {
        width: raster.width,
        height: raster.height,
        color,
        depth,
        profile,
        exif: picture.exif.as_deref(),
        animation: None,
    };
    let mut writer = PngWriter::create_packed(to, spec, ancillary).map_err(written)?;
    running(cancel)?;
    // A piece at a time, so that a cancel is seen.
    writer
        .write_streamed(|out| {
            let mut out = Watched { inner: out, cancel };
            match raster.data.as_ref() {
                Samples::Eight(bytes) => {
                    for piece in bytes.chunks(PIECE) {
                        out.write_all(piece)?;
                    }
                }
                Samples::Sixteen(values) => {
                    let mut bytes = Vec::new();
                    for values in values.chunks(PIECE / 2) {
                        bytes.clear();
                        bytes.extend(values.iter().flat_map(|v| v.to_be_bytes()));
                        out.write_all(&bytes)?;
                    }
                }
            }
            Ok(())
        })
        .map_err(|e| running(cancel).err().unwrap_or_else(|| written(e)))?;
    writer.finish().map_err(written)
}

/// Bytes of pixels given to an encoder between two looks at the cancel.
const PIECE: usize = 64 * 1024;

fn encoder_error(e: image::ImageError) -> Failure {
    Failure::Tool(format!("picture encoder: {e}"))
}

fn colour_type(raster: &Raster) -> image::ExtendedColorType {
    match raster.channels {
        4 => image::ExtendedColorType::Rgba8,
        _ => image::ExtendedColorType::Rgb8,
    }
}

fn bmp(picture: &Picture, cancel: &AtomicBool) -> Result<Vec<u8>, Failure> {
    let raster = Raster::of(
        picture,
        Want {
            white: true,
            ..Want::srgb()
        },
        cancel,
    )?;
    let mut out = Vec::new();
    image::codecs::bmp::BmpEncoder::new(&mut out)
        .encode(
            raster.bytes(),
            raster.width,
            raster.height,
            colour_type(&raster),
        )
        .map_err(encoder_error)?;
    // The header of the file, then the size of the information header, the sides, the planes, the
    // depth, the compression and the size of the pixels come before the print size.
    if let Some((x, y)) = pixels_per_metre(&picture.extras.png)
        && let Some(at) = out.get_mut(38..46)
    {
        at[..4].copy_from_slice(&x.to_le_bytes());
        at[4..].copy_from_slice(&y.to_le_bytes());
    }
    Ok(out)
}

/// A TGA or a QOI file.
fn plain(raster: &Raster, format: Format) -> Result<Vec<u8>, Failure> {
    use image::ImageEncoder;
    let mut out = Vec::new();
    let (data, width, height) = (raster.bytes(), raster.width, raster.height);
    let colour = colour_type(raster);
    match format {
        // Without packing: the packets of the crate cross the lines, which some readers refuse.
        Format::Tga => image::codecs::tga::TgaEncoder::new(&mut out)
            .disable_rle()
            .write_image(data, width, height, colour),
        _ => image::codecs::qoi::QoiEncoder::new(&mut out).write_image(data, width, height, colour),
    }
    .map_err(encoder_error)?;
    Ok(out)
}
