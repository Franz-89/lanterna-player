//! Animated GIF, PNG and WebP made into GIF and WebP a frame at a time. What is held is what the
//! reader draws on, two frames and what the new file shows so far, however many frames there are.
//! Where the size asks, each canvas is made smaller as soon as it is drawn, with the same weights
//! all along, so that what does not change in the source does not change in the new file.
//! Everything is done on the calling thread.

use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::convert::{Choice, Failure, Format, Kind, Loss, Refusal};
use crate::image::convert::check_dimensions;
use crate::image::edit::{Samples, Transfer};
use crate::image::format::ImageFormat;
use crate::image::save::{
    Carried, Followed, Found, OutputFormat, carry, follow, icc_of, light_exif, rescale,
    round_to_eight, turn_here,
};

use super::metadata::{self, losses};
use super::read::failure_of;
use super::resize::Shrinker;
use super::write::{Indexed, ToSrgb, holds_profile, index, lzw, webp_frame};
use super::{Looked, look, picture_facts};

mod source;
#[cfg(test)]
mod tests;

use source::Source;

/// Frames no longer than this are shown for [`SLOWED`] by browsers.
const TOO_SHORT: u64 = 10_000;
const SLOWED: u64 = 100_000;
/// Alpha below this is transparent in a GIF.
const SEEN: u8 = 128;
/// Alpha in this range is seen to be neither opaque nor gone.
const PARTIAL: std::ops::RangeInclusive<u8> = 9..=246;
/// The shortest a frame of a GIF is shown, in hundredths of a second: one of less is slowed down.
const LEAST_GIF: u64 = 2;
/// The longest one frame of a WebP lasts, in milliseconds.
const LONGEST_WEBP: u64 = 0x00FF_FFFF;

/// Whether an animation in a file of `source` stays one in a file of `target`.
pub(crate) fn keeps(source: ImageFormat, target: Format) -> bool {
    matches!(
        source,
        ImageFormat::Gif | ImageFormat::Png | ImageFormat::Webp
    ) && matches!(target, Format::Gif | Format::WebP)
}

/// Whether the file at `path` is an animation that [`convert_animation`] keeps as one in `target`.
pub(crate) fn is_kept(path: &Path, target: Format) -> bool {
    look(path).is_ok_and(|Looked { facts, .. }| {
        facts.sniffed.animated && keeps(facts.sniffed.format, target)
    })
}

/// Writes the animation of `from`, for which [`is_kept`] holds, to the file `to`, which is
/// replaced, and says what of it is not there. `progress` is told the part done, from 0 to 1.
/// After an error `to` is not to be used.
pub(crate) fn convert_animation(
    from: &Path,
    choice: Choice,
    to: &Path,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<Vec<Loss>, Failure> {
    running(cancel)?;
    // Opened first, so that a file that is gone or closed to us says so.
    let file = File::open(from).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => Failure::Missing,
        _ => unreadable(e.to_string()),
    })?;
    let what = picture_facts(from).map_err(Failure::Refused)?;
    let Looked { facts, .. } = look(from).map_err(Failure::Refused)?;
    let (format, orientation) = (facts.sniffed.format, facts.sniffed.orientation);
    let plays = facts.sniffed.loop_count.unwrap_or(0);
    let count = facts.sniffed.frame_count;
    let asked = choice.size_for(Kind::Picture);
    // Before anything is taken for the canvas.
    if let Some(size) = what.size {
        fits(choice.format, size, asked.fit(size).unwrap_or(size))?;
    }
    let mut source = match format {
        ImageFormat::Gif => Source::gif(file)?,
        ImageFormat::Png => Source::png(file)?,
        ImageFormat::Webp => Source::webp(file)?,
        _ => return Err(Failure::Refused(Refusal::NotOffered(choice.format))),
    };
    let (width, height) = source.size;
    // As the canvas is stored, which the longest side does not tell from how it is seen.
    let smaller = asked.fit((width, height));
    let made = smaller.unwrap_or((width, height));
    fits(choice.format, (width, height), made)?;
    let (icc, cicp) = std::mem::take(&mut source.profile);
    let Followed {
        space,
        profile,
        followed,
        lost: profile_lost,
    } = follow(icc, cicp).map_err(failure_of)?;
    let unmanaged = profile_lost
        || source.other_colours
        || !followed && !holds_profile(choice.format, &profile);
    let turned = (2..=8).contains(&orientation);
    let seen = |(width, height): (u32, u32)| {
        if orientation >= 5 && turned {
            (height, width)
        } else {
            (width, height)
        }
    };
    let size = seen(made);
    // The curve the colours are averaged with; one that is not followed is not known here.
    let shrunk = smaller
        .map(|to| {
            let transfer = if followed {
                space.transfer()
            } else {
                Transfer::Srgb
            };
            Shrunk::new((width, height), to, transfer)
        })
        .transpose()?;
    let gif = choice.format == Format::Gif;
    // A GIF says nothing of its colours.
    let colours = if gif {
        ToSrgb::new(&space, &Samples::Eight(Vec::new()))
    } else {
        None
    };

    let (exif, mut lost) = light_exif(from, &facts);
    lost.extend(what.lost.iter().copied());
    let mut carried = carry(
        from,
        &facts,
        OutputFormat::Png,
        (size, !turned),
        Found {
            exif,
            lost: Vec::new(),
        },
    );
    // What the metadata says in pixels, and what of it cannot be brought to the new size.
    let mut unscaled = Vec::new();
    if smaller.is_some() {
        let said = carried.dropped.len();
        rescale(&mut carried, seen((width, height)), size, !turned);
        unscaled = carried.dropped.split_off(said);
    }
    let Carried { exif, xmp, .. } = carried;
    let xmp = xmp.map(String::into_bytes);

    // In a GIF the delays are hundredths of a second.
    let clock = if gif {
        Clock::new(10_000, LEAST_GIF)
    } else {
        Clock::new(1_000, 1)
    };
    let mut frames = Frames {
        source,
        clock,
        count,
        orientation,
        size: (width, height),
        shrunk,
        threshold: gif,
        colours,
        partial: false,
        cancel,
        progress,
    };
    let mut current = Vec::new();
    let mut next = Vec::new();
    let Some(mut shown_for) = frames.next(&mut current)? else {
        return Err(unreadable("there is no picture in the file"));
    };
    let out = BufWriter::new(File::create(to)?);
    let mut writer = if gif {
        Writer::Gif(GifWriter::new(out, size, plays)?)
    } else {
        let icc = icc_of(&profile);
        let metadata = WebpMetadata { icc, exif, xmp };
        Writer::Webp(WebpWriter::new(out, size, plays, choice, metadata)?)
    };
    let mut colours_lost = false;
    while let Some(lasts) = frames.next(&mut next)? {
        // A frame that changes nothing only makes the one before it last longer.
        if next == current {
            shown_for += lasts;
            continue;
        }
        colours_lost |= writer.add(&current, Some(&next), shown_for, cancel)?;
        std::mem::swap(&mut current, &mut next);
        shown_for = lasts;
    }
    colours_lost |= writer.add(&current, None, shown_for, cancel)?;
    writer.finish()?;
    running(cancel)?;

    let mut dropped = what.lost.clone();
    dropped.extend(unscaled);
    let mut losses = losses(
        &metadata::Source {
            dropped: &dropped,
            held: what.held,
            animated: false,
            flattened: gif && frames.partial,
            shallower: what.sixteen,
            unmanaged,
        },
        choice.format,
    );
    if colours_lost {
        losses.push(Loss::Colours);
    }
    Ok(losses)
}

fn running(cancel: &AtomicBool) -> Result<(), Failure> {
    if cancel.load(Ordering::Relaxed) {
        Err(Failure::Cancelled)
    } else {
        Ok(())
    }
}

fn unreadable(why: impl Into<String>) -> Failure {
    Failure::Refused(Refusal::Unreadable(why.into()))
}

fn cut() -> Failure {
    unreadable("the file is cut short")
}

/// Whether a canvas of `width` x `height` is one that is read, and the size `made` of it one that
/// a file of `format` can hold.
fn fits(format: Format, (width, height): (u32, u32), made: (u32, u32)) -> Result<(), Failure> {
    check_dimensions(width, height).map_err(|e| unreadable(e.to_string()))?;
    let side = if format == Format::WebP {
        16_383
    } else {
        65_535
    };
    if made.0.max(made.1) > side {
        return Err(Failure::Refused(Refusal::TooLarge));
    }
    Ok(())
}

/// `len` bytes of zero, or a failure where the memory is not there.
fn zeroed(len: usize) -> Result<Vec<u8>, Failure> {
    let mut out = Vec::new();
    out.try_reserve_exact(len)
        .map_err(|_| Failure::Tool("not enough memory".into()))?;
    out.resize(len, 0);
    Ok(out)
}

/// Times of the source, in microseconds, told in the units of the new file. The rounding is of the
/// time since the start, so that it does not add up along the animation.
struct Clock {
    unit: u64,
    /// The fewest units a frame of the new file lasts.
    least: u64,
    passed: u64,
    told: u64,
}

impl Clock {
    fn new(unit: u64, least: u64) -> Self {
        Clock {
            unit,
            least,
            passed: 0,
            told: 0,
        }
    }

    /// The units a frame of `micros` lasts; `None` when it is too short to be there, and the one
    /// after it takes its place.
    fn frame(&mut self, micros: u64) -> Option<u64> {
        self.passed += if micros <= TOO_SHORT { SLOWED } else { micros };
        let now = (self.passed + self.unit / 2) / self.unit;
        let lasts = now.saturating_sub(self.told);
        if lasts < self.least {
            return None;
        }
        self.told = now;
        Some(lasts)
    }
}

/// What makes the canvas of the source smaller.
struct Shrunk {
    shrinker: Shrinker<u8>,
    /// The canvas as it was last made.
    canvas: Vec<u8>,
    size: (u32, u32),
}

impl Shrunk {
    fn new(from: (u32, u32), to: (u32, u32), transfer: Transfer) -> Result<Self, Failure> {
        Ok(Shrunk {
            shrinker: Shrinker::new(from, to, transfer)?,
            canvas: zeroed(to.0 as usize * to.1 as usize * 4)?,
            size: to,
        })
    }
}

/// The frames of the source as the new file takes them.
struct Frames<'a> {
    source: Source,
    clock: Clock,
    count: Option<u32>,
    orientation: u8,
    /// Of the canvas of the source.
    size: (u32, u32),
    shrunk: Option<Shrunk>,
    /// Transparency is on or off.
    threshold: bool,
    colours: Option<ToSrgb>,
    /// A pixel was seen to be neither opaque nor gone.
    partial: bool,
    cancel: &'a AtomicBool,
    progress: &'a dyn Fn(f32),
}

impl Frames<'_> {
    /// Puts the next frame into `into` and returns how long it lasts.
    fn next(&mut self, into: &mut Vec<u8>) -> Result<Option<u64>, Failure> {
        let mut left_out = false;
        loop {
            running(self.cancel)?;
            let Some(micros) = self.source.draw()? else {
                // The last frames were too short to be there: the very last one is shown.
                if left_out {
                    self.take(into)?;
                    return Ok(Some(self.clock.least));
                }
                return Ok(None);
            };
            if let Some(count) = self.count {
                (self.progress)((self.source.drawn as f32 / count.max(1) as f32).min(1.0));
            }
            match self.clock.frame(micros) {
                Some(lasts) => {
                    self.take(into)?;
                    return Ok(Some(lasts));
                }
                None => left_out = true,
            }
        }
    }

    /// The canvas as it is now, made what the new file takes.
    fn take(&mut self, into: &mut Vec<u8>) -> Result<(), Failure> {
        // What is made smaller has soft edges whatever the source has.
        let marks = self.shrunk.is_none();
        let mut canvas = self.source.canvas();
        let (mut width, mut height) = self.size;
        if let Some(shrunk) = &mut self.shrunk {
            // What is partly there is looked for in the source.
            if self.threshold {
                self.partial |= canvas
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| PARTIAL.contains(&p[3]));
            }
            shrunk
                .shrinker
                .run(canvas, 4, &mut shrunk.canvas, self.cancel)?;
            (canvas, (width, height)) = (&shrunk.canvas, shrunk.size);
        }
        into.clear();
        if (2..=8).contains(&self.orientation) {
            into.resize(canvas.len(), 0);
            let size = (width as usize, height as usize);
            // Not `upright`, whose threads are those of every core.
            turn_here(canvas, 4, self.orientation, size, into);
        } else {
            into.extend_from_slice(canvas);
        }
        if !self.threshold {
            return Ok(());
        }
        for row in into.chunks_mut(width as usize * 4) {
            running(self.cancel)?;
            for pixel in row.as_chunks_mut::<4>().0 {
                self.partial |= marks && PARTIAL.contains(&pixel[3]);
                if pixel[3] < SEEN {
                    *pixel = [0; 4];
                    continue;
                }
                pixel[3] = u8::MAX;
                if let Some(colours) = &self.colours {
                    let wide = [pixel[0], pixel[1], pixel[2]].map(|c| u16::from(c) * 257);
                    let rgb = colours.apply(wide);
                    for (to, from) in pixel.iter_mut().zip(rgb) {
                        *to = round_to_eight(from);
                    }
                }
            }
        }
        Ok(())
    }
}

/// A rectangle of a canvas: left, top, width and height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Area {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

impl Area {
    /// The smallest area around the pixels of an RGBA canvas `width` wide that `wanted` picks,
    /// which is given the pixel and the number of its first byte. It picks none in a row that is
    /// as in `against`: most are, and those are told apart at once.
    fn around(
        canvas: &[u8],
        against: &[u8],
        width: usize,
        wanted: impl Fn(&[u8], usize) -> bool,
    ) -> Option<Area> {
        let (mut left, mut right, mut top, mut bottom) = (width, 0, usize::MAX, 0);
        let rows = canvas.chunks_exact(width * 4);
        for (y, (row, other)) in rows.zip(against.chunks_exact(width * 4)).enumerate() {
            if row == other {
                continue;
            }
            let start = y * width * 4;
            let mut pixels = row.as_chunks::<4>().0.iter().enumerate();
            let Some((first, _)) = pixels.find(|(x, p)| wanted(*p, start + x * 4)) else {
                continue;
            };
            let last = row
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .rfind(|(x, p)| wanted(*p, start + x * 4))
                .map_or(first, |(x, _)| x);
            left = left.min(first);
            right = right.max(last + 1);
            top = top.min(y);
            bottom = y + 1;
        }
        (top != usize::MAX).then(|| Area {
            x: left,
            y: top,
            w: right - left,
            h: bottom - top,
        })
    }

    fn join(a: Option<Area>, b: Option<Area>) -> Option<Area> {
        let (Some(a), Some(b)) = (a, b) else {
            return a.or(b);
        };
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        Some(Area {
            x,
            y,
            w: (a.x + a.w).max(b.x + b.w) - x,
            h: (a.y + a.h).max(b.y + b.h) - y,
        })
    }

    /// The bytes of each of its rows in a canvas `width` wide.
    fn rows(self, width: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
        (self.y..self.y + self.h).map(move |y| {
            let start = (y * width + self.x) * 4;
            start..start + self.w * 4
        })
    }
}

enum Writer {
    Gif(GifWriter),
    Webp(WebpWriter),
}

impl Writer {
    /// Adds `current`, shown for `lasts` units, after which `next` comes. One shown for longer than
    /// a frame of the format can say is there again until its time is over. Returns whether
    /// colours were lost.
    fn add(
        &mut self,
        current: &[u8],
        next: Option<&[u8]>,
        mut lasts: u64,
        cancel: &AtomicBool,
    ) -> Result<bool, Failure> {
        let (least, longest) = match self {
            Writer::Gif(_) => (LEAST_GIF, u64::from(u16::MAX)),
            Writer::Webp(_) => (1, LONGEST_WEBP),
        };
        let mut colours_lost = false;
        while lasts > longest {
            // What is left is not too short for a frame.
            let part = longest.min(lasts - least);
            colours_lost |= self.add_one(current, Some(current), part, cancel)?;
            lasts -= part;
        }
        Ok(colours_lost | self.add_one(current, next, lasts, cancel)?)
    }

    fn add_one(
        &mut self,
        current: &[u8],
        next: Option<&[u8]>,
        lasts: u64,
        cancel: &AtomicBool,
    ) -> Result<bool, Failure> {
        match self {
            Writer::Gif(gif) => gif.add(current, next, lasts, cancel),
            Writer::Webp(webp) => webp.add(current, lasts, cancel).map(|()| false),
        }
    }

    fn finish(self) -> Result<(), Failure> {
        match self {
            Writer::Gif(gif) => gif.finish(),
            Writer::Webp(webp) => webp.finish(),
        }
    }
}

/// Each frame holds what has changed of the one before it, with a palette of its own; what has not
/// changed is left transparent, and stays.
struct GifWriter {
    encoder: ::gif::Encoder<BufWriter<File>>,
    width: usize,
    /// What a viewer has on screen before the next frame.
    screen: Vec<u8>,
    part: Vec<u8>,
    first: bool,
}

fn gif_failure(e: ::gif::EncodingError) -> Failure {
    match e {
        ::gif::EncodingError::Io(e) => e.into(),
        e => Failure::Tool(format!("GIF encoder: {e}")),
    }
}

impl GifWriter {
    fn new(out: BufWriter<File>, (width, height): (u32, u32), plays: u32) -> Result<Self, Failure> {
        let mut encoder =
            ::gif::Encoder::new(out, width as u16, height as u16, &[]).map_err(gif_failure)?;
        // A GIF counts the passes after the first one, and says nothing for a single one.
        let repeat = match plays {
            0 => Some(::gif::Repeat::Infinite),
            1 => None,
            n => Some(::gif::Repeat::Finite(
                u16::try_from(n - 1).unwrap_or(u16::MAX),
            )),
        };
        if let Some(repeat) = repeat {
            encoder.set_repeat(repeat).map_err(gif_failure)?;
        }
        Ok(GifWriter {
            encoder,
            width: width as usize,
            screen: zeroed(width as usize * height as usize * 4)?,
            part: Vec::new(),
            first: true,
        })
    }

    fn add(
        &mut self,
        current: &[u8],
        next: Option<&[u8]>,
        lasts: u64,
        cancel: &AtomicBool,
    ) -> Result<bool, Failure> {
        let width = self.width;
        // What the next frame no longer has can only go when this one is taken away.
        let goes = next.and_then(|next| {
            Area::around(current, next, width, |p, at| p[3] != 0 && next[at + 3] == 0)
        });
        let screen = &self.screen;
        let changed = Area::around(current, screen, width, |p, at| *p != screen[at..at + 4]);
        let area = Area::join(changed, goes).unwrap_or(Area {
            x: 0,
            y: 0,
            w: 1,
            h: 1,
        });
        // What the first frame does not cover is painted black by `ffmpeg` when the frame has no
        // index that is transparent.
        let uncovered = std::mem::take(&mut self.first) && area.w * area.h * 4 < self.screen.len();
        self.part.clear();
        for row in area.rows(width) {
            let new = current[row.clone()].as_chunks::<4>().0;
            let old = self.screen[row].as_chunks::<4>().0;
            for (new, old) in new.iter().zip(old) {
                self.part
                    .extend_from_slice(if new == old { &[0; 4] } else { new });
            }
        }
        let Indexed {
            indices,
            palette,
            transparent,
            colours_lost,
            // A decoder such as `ffmpeg`'s clears a frame taken away only if it has an index
            // that is transparent.
        } = index(&self.part, 4, area.w, goes.is_some() || uncovered, cancel)?;
        let buffer = lzw(&indices, cancel)?;
        self.encoder
            .write_lzw_pre_encoded_frame(&::gif::Frame {
                left: area.x as u16,
                top: area.y as u16,
                width: area.w as u16,
                height: area.h as u16,
                delay: lasts as u16,
                dispose: if goes.is_some() {
                    ::gif::DisposalMethod::Background
                } else {
                    ::gif::DisposalMethod::Keep
                },
                transparent,
                palette: Some(palette),
                buffer: buffer.into(),
                ..Default::default()
            })
            .map_err(gif_failure)?;
        self.screen.copy_from_slice(current);
        if goes.is_some() {
            for row in area.rows(width) {
                self.screen[row].fill(0);
            }
        }
        Ok(colours_lost)
    }

    fn finish(self) -> Result<(), Failure> {
        self.encoder.into_inner().map_err(gif_failure)?.flush()?;
        Ok(())
    }
}

struct WebpMetadata {
    icc: Option<Vec<u8>>,
    exif: Option<Vec<u8>>,
    xmp: Option<Vec<u8>>,
}

/// The container is written here, a frame at a time, and libwebp makes the picture of each: the
/// rectangle that has changed, which replaces what was there.
struct WebpWriter {
    out: BufWriter<File>,
    size: (u32, u32),
    choice: Choice,
    /// The last frame written.
    previous: Vec<u8>,
    alpha: bool,
    metadata: WebpMetadata,
}

const HAS_ICC: u8 = 0x20;
const HAS_ALPHA: u8 = 0x10;
const HAS_EXIF: u8 = 0x08;
const HAS_XMP: u8 = 0x04;
const ANIMATED: u8 = 0x02;
/// Where the flags of the `VP8X` chunk are in the file.
const FLAGS_AT: u64 = 20;

fn chunk(out: &mut impl Write, name: &[u8; 4], data: &[u8]) -> io::Result<()> {
    let length = u32::try_from(data.len()).map_err(io::Error::other)?;
    out.write_all(name)?;
    out.write_all(&length.to_le_bytes())?;
    out.write_all(data)?;
    // A chunk of odd length is followed by a zero.
    if data.len() % 2 == 1 {
        out.write_all(&[0])?;
    }
    Ok(())
}

fn three(value: usize) -> [u8; 3] {
    let [a, b, c, _] = (value as u32).to_le_bytes();
    [a, b, c]
}

impl WebpWriter {
    fn new(
        mut out: BufWriter<File>,
        size: (u32, u32),
        plays: u32,
        choice: Choice,
        metadata: WebpMetadata,
    ) -> Result<Self, Failure> {
        // The length and the flags are written again at the end.
        out.write_all(b"RIFF\0\0\0\0WEBP")?;
        let mut head = vec![ANIMATED, 0, 0, 0];
        head.extend_from_slice(&three(size.0 as usize - 1));
        head.extend_from_slice(&three(size.1 as usize - 1));
        chunk(&mut out, b"VP8X", &head)?;
        if let Some(icc) = &metadata.icc {
            chunk(&mut out, b"ICCP", icc)?;
        }
        // A background that is not there, and the number of times it plays, 0 for ever.
        let mut anim = vec![0; 4];
        anim.extend_from_slice(&u16::try_from(plays).unwrap_or(u16::MAX).to_le_bytes());
        chunk(&mut out, b"ANIM", &anim)?;
        Ok(WebpWriter {
            out,
            size,
            choice,
            previous: Vec::new(),
            alpha: false,
            metadata,
        })
    }

    fn add(&mut self, current: &[u8], lasts: u64, cancel: &AtomicBool) -> Result<(), Failure> {
        let width = self.size.0 as usize;
        let previous = &self.previous;
        let area = if previous.is_empty() {
            Area {
                x: 0,
                y: 0,
                w: width,
                h: self.size.1 as usize,
            }
        } else {
            let changed =
                Area::around(current, previous, width, |p, at| *p != previous[at..at + 4]);
            let area = changed.unwrap_or(Area {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            });
            // A frame starts at even places.
            Area {
                x: area.x & !1,
                y: area.y & !1,
                w: area.w + (area.x & 1),
                h: area.h + (area.y & 1),
            }
        };
        let mut part = Vec::with_capacity(area.w * area.h * 4);
        for row in area.rows(width) {
            part.extend_from_slice(&current[row]);
        }
        self.alpha |= part.iter().skip(3).step_by(4).any(|a| *a != u8::MAX);
        let size = (area.w as u32, area.h as u32);
        let pictures = webp_frame(size, part, self.choice.quality, cancel)?;
        let mut frame = Vec::with_capacity(16 + pictures.len());
        frame.extend_from_slice(&three(area.x / 2));
        frame.extend_from_slice(&three(area.y / 2));
        frame.extend_from_slice(&three(area.w - 1));
        frame.extend_from_slice(&three(area.h - 1));
        frame.extend_from_slice(&three(lasts as usize));
        // Not blended with what is there, and not taken away after.
        frame.push(0b10);
        frame.extend_from_slice(&pictures);
        chunk(&mut self.out, b"ANMF", &frame)?;
        self.previous.clear();
        self.previous.extend_from_slice(current);
        Ok(())
    }

    fn finish(mut self) -> Result<(), Failure> {
        let mut flags = ANIMATED;
        if self.alpha {
            flags |= HAS_ALPHA;
        }
        if self.metadata.icc.is_some() {
            flags |= HAS_ICC;
        }
        if let Some(exif) = &self.metadata.exif {
            flags |= HAS_EXIF;
            chunk(&mut self.out, b"EXIF", exif)?;
        }
        if let Some(xmp) = &self.metadata.xmp {
            flags |= HAS_XMP;
            chunk(&mut self.out, b"XMP ", xmp)?;
        }
        let length = self.out.stream_position()?;
        let length = u32::try_from(length - 8)
            .map_err(|_| Failure::Tool("the animation is too large for a WebP".into()))?;
        self.out.seek(SeekFrom::Start(4))?;
        self.out.write_all(&length.to_le_bytes())?;
        self.out.seek(SeekFrom::Start(FLAGS_AT))?;
        self.out.write_all(&[flags])?;
        self.out.flush()?;
        Ok(())
    }
}
