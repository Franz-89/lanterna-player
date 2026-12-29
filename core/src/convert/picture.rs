//! The plan of a picture, from what its headers say, and the readers its workers share.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use super::plan::{Lane, Plan, Skip, Task, Work};
use super::{Choice, Failure, Format, Kind, Loss, Refusal, Size};
use crate::common::util::lock;
use crate::engine::mpv::MpvLib;
use crate::image::export::{self, Encoders, PictureFacts, PictureReader};
use crate::image::format::ImageFormat;

#[cfg(test)]
mod tests;

/// What libmpv and a started `ffmpeg` hold besides the picture.
const MPV: u64 = 32 << 20;
const FFMPEG: u64 = 16 << 20;
/// What the decoders and encoders of this program take whatever the size of the picture.
const BUFFERS: u64 = 16 << 20;
/// Bytes for each pixel that the alpha plane of an AVIF takes.
const ALPHA: u64 = 8;

/// The plan for the picture `facts` describes. `encoders` is what writes it.
pub(crate) fn plan_picture(facts: &PictureFacts, choice: Choice, encoders: &Encoders) -> Plan {
    let format = choice.format;
    if !Format::all_for(Kind::Picture).contains(&format) {
        return Plan::Refuse(Refusal::NotOffered(format));
    }
    // An animation says how far it is, from 0 to 1.
    let animation = facts.frames > 1 && export::keeps(facts.format, format);
    // The size the new file is made smaller to.
    let asked = choice.size_for(Kind::Picture);
    let smaller = facts.size.and_then(|size| asked.fit(size));
    // Not known, it may well have to be: that is settled once the picture is decoded.
    let may_shrink = smaller.is_some() || facts.size.is_none() && asked != Size::Original;
    // Made again only to be smaller, or to join the two lenses of a camera.
    if format_of(facts.format) == Some(format)
        && (choice.quality == super::Quality::High || !format.has_quality(Kind::Picture))
        && !may_shrink
        && !facts.unrolled
    {
        return Plan::Skip(Skip::SameFormat);
    }
    let size = smaller.or(facts.size);
    if let Some(size) = size
        && let Err(refusal) = export::fits(format, size, encoders)
    {
        return Plan::Refuse(refusal);
    }
    // Uncompressed files have a size known from the start.
    let bytes = size
        .filter(|_| matches!(format, Format::Bmp | Format::Tga))
        .map(|(width, height)| u64::from(width) * u64::from(height) * 3);
    Plan::Work(Work {
        lane: Lane::Light,
        lost: export::will_lose(facts, format),
        seconds: animation.then_some(1.0),
        // The check for a damaged source is of one sound track alone.
        whole: None,
        bytes,
        task: Task::Picture {
            choice,
            memory: memory(facts, format, smaller, encoders),
            encoders: encoders.clone(),
        },
    })
}

/// The format a file of `source` is in already.
fn format_of(source: ImageFormat) -> Option<Format> {
    Some(match source {
        ImageFormat::Jpeg => Format::Jpg,
        ImageFormat::Png => Format::Png,
        ImageFormat::Webp => Format::WebP,
        ImageFormat::Avif => Format::Avif,
        ImageFormat::Tiff => Format::Tiff,
        ImageFormat::Bmp => Format::Bmp,
        ImageFormat::Gif => Format::Gif,
        ImageFormat::Tga => Format::Tga,
        ImageFormat::Qoi => Format::Qoi,
        _ => return None,
    })
}

/// The bytes the conversion holds at its peak, of this program and of the ones it starts; `None`
/// when the headers do not give the size. The figures for each pixel are a little above what was
/// measured on pictures of 12 and 48 megapixels. `smaller` is the size the picture is made before
/// it is written: it is read at its own.
fn memory(
    facts: &PictureFacts,
    format: Format,
    smaller: Option<(u32, u32)>,
    encoders: &Encoders,
) -> Option<u64> {
    let (width, height) = facts.size?;
    let pixels = u64::from(width) * u64::from(height);
    if facts.frames > 1 && export::keeps(facts.format, format) {
        return Some(animation_memory(facts, format, smaller));
    }
    let depth = if facts.sixteen { 2 } else { 1 };
    let webp = facts.format == ImageFormat::Webp && facts.frames == 1;
    let by_core = webp || matches!(facts.format, ImageFormat::Jpeg | ImageFormat::Png);
    // Not known is taken for there.
    let clear = facts.transparent != Some(false);
    // The decoded picture, which stays until the file is written.
    let held = if by_core && !webp && !clear { 3 } else { 4 } * depth;
    let reading = if by_core {
        // A turned picture is copied, and one of 16 bits is read through a second buffer; so is
        // a lossless WebP, whose file is in memory as well.
        2 * held
    } else if facts.format.needs_conversion() {
        // Camera files and the like, made into a PNG first.
        48
    } else {
        // libmpv, which holds more for the tiles of a HEIC; transparency adds to it, as a
        // plane decoded on its own (HEIC, AVIF) or a fourth channel copied.
        let per_sample = if facts.format == ImageFormat::Heif {
            18
        } else {
            16
        };
        (per_sample + if clear { 5 } else { 0 }) * depth
    };
    // The picture of the two lenses, beside the sphere made of it.
    let joining = if facts.unrolled { 2 * held } else { 0 };
    let (new_width, new_height) = smaller.unwrap_or((width, height));
    let new_pixels = u64::from(new_width) * u64::from(new_height);
    // The decoded picture stays until the smaller one is made of it, beside what the filter works
    // in.
    let shrinking = smaller.map_or(0, |new| {
        (pixels + new_pixels) * held + export::shrink_memory((width, height), new)
    });
    let svt = format == Format::Avif && encoders.takes_svt((new_width, new_height));
    // What the writing takes besides the decoded picture.
    let writing = match format {
        Format::Jpg | Format::Png => 4,
        Format::Tiff => 6,
        // Nine tenths of it is `ffmpeg`, and the alpha plane is a second encode.
        Format::Avif if svt => 31 + if clear { ALPHA } else { 0 },
        Format::Avif => 20,
        Format::Bmp => 10,
        // The colours under transparent pixels and the plane of transparency cost much.
        Format::WebP if clear => 46,
        // What libwebp keeps grows with the detail.
        Format::WebP => 14,
        _ => 8,
    };
    let base = if by_core { BUFFERS } else { MPV } + if svt { FFMPEG } else { 0 };
    let file = if webp { facts.bytes } else { 0 };
    let peak = (pixels * reading.max(joining))
        .max(shrinking)
        .max(new_pixels * (held + writing));
    Some(base + file + peak)
}

/// An animation is converted a frame at a time: whatever their number, what is held is the canvas
/// of the source (and the one libwebp keeps to go back to), two frames, what the new file shows
/// so far, and the writing of one frame. A WebP is read whole. Made `smaller`, the frames and what
/// is shown are of the new size, beside one more canvas of it and what the filter works in.
fn animation_memory(facts: &PictureFacts, format: Format, smaller: Option<(u32, u32)>) -> u64 {
    let (width, height) = facts.size.unwrap_or_default();
    let pixels = |(width, height): (u32, u32)| u64::from(width) * u64::from(height);
    // The canvas drawn on; two more, those libwebp keeps, or a decoded frame and the canvas as
    // it was before it.
    let drawn = 3 * 4;
    // Two frames, and what the new file shows.
    let made = 3 * 4;
    let writing = match format {
        // The changed part and its indices.
        Format::Gif => 6,
        // With transparency the colours under it are made up, and it is a plane of its own.
        _ if facts.transparent == Some(false) => 14,
        _ => 46,
    };
    let file = if facts.format == ImageFormat::Webp {
        facts.bytes
    } else {
        0
    };
    let source = pixels((width, height));
    let held = match smaller {
        None => source * (drawn + made + writing),
        Some(new) => {
            source * drawn
                + pixels(new) * (made + 4 + writing)
                + export::shrink_memory((width, height), new)
        }
    };
    BUFFERS + file + held
}

/// The picture readers of a batch: each worker takes one for a file and gives it back, so that
/// a libmpv is started once and not for each picture.
pub(super) struct Readers {
    mpv: Option<Arc<MpvLib>>,
    cache_dir: PathBuf,
    idle: Mutex<Vec<PictureReader>>,
}

impl Readers {
    pub(super) fn new(mpv: Option<Arc<MpvLib>>, cache_dir: &Path) -> Readers {
        Readers {
            mpv,
            cache_dir: cache_dir.to_path_buf(),
            idle: Mutex::default(),
        }
    }

    /// Writes the picture of `source` into `output` and says what of it is not there.
    pub(super) fn convert(
        &self,
        source: &Path,
        choice: Choice,
        encoders: &Encoders,
        output: &Path,
        cancel: &AtomicBool,
        progress: &dyn Fn(f32),
    ) -> Result<Vec<Loss>, Failure> {
        // By what the file is now, which may have changed since it was planned.
        if export::is_kept(source, choice.format) {
            return export::convert_animation(source, choice, output, cancel, progress);
        }
        // The last one given back first: as few are started as work at once.
        let mut reader = lock(&self.idle)
            .pop()
            .unwrap_or_else(|| PictureReader::new(self.mpv.clone(), &self.cache_dir));
        let picture = reader.read_sized(source, choice.size_for(Kind::Picture), cancel);
        lock(&self.idle).push(reader);
        export::write(&picture?, choice, encoders, output, cancel)
    }

    /// Ends the readers kept; a picture that comes later starts another.
    pub(super) fn close(&self) {
        let idle = std::mem::take(&mut *lock(&self.idle));
        drop(idle);
    }
}
