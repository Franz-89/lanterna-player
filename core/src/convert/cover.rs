//! The picture of a sound file: which formats keep it, and the Vorbis comment Opus and OGG take
//! it in, as `ffmpeg` cannot copy a picture into them.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hasher};
use std::io::{self, Read};
use std::path::Path;
use std::process::ChildStdout;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::read::Chapter;
use super::{Failure, Format};
use crate::common::priority;
use crate::common::process::{CANCELLED, children, file_arg, run_pipe_spawned};
use crate::common::util::lock;

#[cfg(test)]
mod tests;

/// The largest picture that is put in a comment.
const LIMIT: u64 = 32 * 1024 * 1024;
/// The most the metadata files remembered may take together; one of a picture of [`LIMIT`] takes
/// some 45 MiB.
const BUDGET: usize = 64 * 1024 * 1024;
/// How many pictures are remembered.
const REMEMBERED: usize = 8;
/// What a metadata file starts with; alone it says nothing.
pub(crate) const NO_PICTURE: &str = ";FFMETADATA1\n";

/// A picture that goes into the new file through a metadata file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Picture {
    /// What `-map` takes it out of the source with.
    pub stream: String,
    pub mime: &'static str,
}

/// The type of a picture of the decoder `codec`.
pub(crate) fn mime(codec: &str) -> Option<&'static str> {
    match codec {
        "mjpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

/// Whether a file of `format` can hold a picture of the decoder `codec` as it is.
pub(crate) fn keeps(format: Format, codec: &str) -> bool {
    match codec {
        "mjpeg" | "png" => format != Format::Wav,
        "webp" | "bmp" => matches!(
            format,
            Format::Mp3 | Format::Aiff | Format::Flac | Format::Opus | Format::Ogg
        ),
        // The muxer of FLAC writes no GIF.
        "gif" => matches!(
            format,
            Format::Mp3 | Format::Aiff | Format::Opus | Format::Ogg
        ),
        _ => false,
    }
}

/// Whether a picture of `bytes` is small enough for a file of `format`: the block of a FLAC is
/// under 16 MiB, and a tag of Opus and OGG takes [`LIMIT`].
pub(crate) fn fits(format: Format, bytes: u64) -> bool {
    match format {
        // Some 40 bytes of the block say what the picture is.
        Format::Flac => bytes < (16 << 20) - 40,
        Format::Opus | Format::Ogg => bytes <= LIMIT,
        _ => true,
    }
}

/// The value of `METADATA_BLOCK_PICTURE`: the picture block of FLAC for a front cover, in base64.
pub(crate) fn vorbis_picture(image: &[u8], mime: &str, width: u32, height: u32) -> String {
    let length = |bytes: &[u8]| u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    let mut block = Vec::with_capacity(32 + mime.len() + image.len());
    let number = |block: &mut Vec<u8>, n: u32| block.extend(n.to_be_bytes());
    number(&mut block, 3);
    number(&mut block, length(mime.as_bytes()));
    block.extend(mime.as_bytes());
    // No description; then the size, 24 bits a pixel and no palette.
    for field in [0, width, height, 24, 0, length(image)] {
        number(&mut block, field);
    }
    block.extend(image);
    base64(&block)
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = Vec::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let mut three = [0; 3];
        three[..chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes([0, three[0], three[1], three[2]]);
        for n in 0..4 {
            text.push(if n <= chunk.len() {
                DIGITS[(bits >> (18 - 6 * n)) as usize & 63]
            } else {
                b'='
            });
        }
    }
    text.into_iter().map(char::from).collect()
}

/// A metadata file of `ffmpeg` holding `picture` as `METADATA_BLOCK_PICTURE`.
pub(crate) fn metadata_file(picture: &str) -> String {
    let mut text = String::with_capacity(picture.len() + 64);
    text.push_str(NO_PICTURE);
    text.push_str("METADATA_BLOCK_PICTURE=");
    escape(&mut text, picture);
    text.push('\n');
    text
}

/// The lines of a metadata file that set `tags`.
pub(crate) fn metadata_lines(tags: &[(String, String)]) -> String {
    let mut text = String::new();
    for (name, value) in tags {
        escape(&mut text, name);
        text.push('=');
        escape(&mut text, value);
        text.push('\n');
    }
    text
}

/// The sections of a metadata file that set `chapters`, the last of which ends at `end` seconds.
/// They follow its tags.
pub(crate) fn chapter_sections(chapters: &[Chapter], end: f64) -> String {
    // A cast from `f64` takes what is below zero for zero.
    let ms = |seconds: f64| (seconds * 1000.0).round() as u64;
    let mut text = String::new();
    for (i, chapter) in chapters.iter().enumerate() {
        let start = ms(chapter.start);
        let end = ms(chapters.get(i + 1).map_or(end, |next| next.start)).max(start);
        let _ = write!(
            text,
            "[CHAPTER]\nTIMEBASE=1/1000\nSTART={start}\nEND={end}\n"
        );
        if let Some(title) = &chapter.title {
            text.push_str("title=");
            escape(&mut text, title);
            text.push('\n');
        }
    }
    text
}

fn escape(text: &mut String, part: &str) {
    for c in part.chars() {
        if matches!(c, '=' | ';' | '#' | '\\' | '\n' | '\r') {
            text.push('\\');
        }
        text.push(c);
    }
}

/// The width and height a PNG or JPEG says it has; zeros, for unknown, for any other picture.
fn dimensions(image: &[u8]) -> (u32, u32) {
    let number = |at: usize, bytes: usize| -> u32 {
        image
            .get(at..at + bytes)
            .map_or(0, |b| b.iter().fold(0, |n, &b| n << 8 | u32::from(b)))
    };
    if image.starts_with(b"\x89PNG\r\n\x1a\n") {
        return (number(16, 4), number(20, 4));
    }
    if image.starts_with(&[0xFF, 0xD8]) {
        let mut at = 2;
        while image.get(at) == Some(&0xFF) {
            let Some(&marker) = image.get(at + 1) else {
                break;
            };
            // The start of a frame; C4, C8 and CC are tables.
            if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
                return (number(at + 7, 2), number(at + 5, 2));
            }
            at += 2 + number(at + 2, 2) as usize;
        }
    }
    (0, 0)
}

/// The picture that `-map stream` gives of `source`, taken out by a short run of `ffmpeg`; `None`
/// when it could not be taken or is over [`LIMIT`].
pub(crate) fn take(
    program: &Path,
    source: &Path,
    stream: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Option<Vec<u8>>, Failure> {
    let mut args: Vec<OsString> = ["-nostdin", "-hide_banner", "-v", "error", "-i"]
        .map(OsString::from)
        .to_vec();
    args.push(file_arg(source));
    let rest = [
        "-map",
        stream,
        "-c",
        "copy",
        "-frames:v",
        "1",
        "-f",
        "image2pipe",
        "pipe:1",
    ];
    args.extend(rest.map(OsString::from));
    let read = |mut out: ChildStdout| {
        let mut image = Vec::new();
        out.by_ref().take(LIMIT + 1).read_to_end(&mut image)?;
        io::copy(&mut out, &mut io::sink())?;
        Ok(image)
    };
    // At the priority of the run that follows.
    let taken = run_pipe_spawned(program, &args, timeout, cancel, read, |command| {
        priority::lower_child(command);
        let child = command.spawn()?;
        children::adopt(&child);
        Ok(child)
    });
    match taken {
        Ok(image) if !image.is_empty() && image.len() as u64 <= LIMIT => Ok(Some(image)),
        Err(e) if e == CANCELLED => Err(Failure::Cancelled),
        // A source that cannot be read fails in the run that follows.
        taken => {
            if let Err(e) = taken {
                log::warn!("convert: cannot take a picture out: {e}");
            }
            Ok(None)
        }
    }
}

/// What tells a picture from another, without keeping it: its length, a hash and its type.
type Picked = (usize, u64, &'static str);

/// The metadata files of the pictures taken so far, so that the songs of an album that share one
/// have it encoded once.
#[derive(Default)]
pub(crate) struct Pictures {
    /// The latest last.
    made: Mutex<VecDeque<(Picked, Arc<[u8]>)>>,
}

impl Pictures {
    /// The metadata file for `picture` of `source`, taken out by a short run of `ffmpeg`; the
    /// flag is false when the picture could not be taken or is over [`LIMIT`], and the file then
    /// holds none.
    pub fn metadata(
        &self,
        program: &Path,
        source: &Path,
        picture: &Picture,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<(Arc<[u8]>, bool), Failure> {
        Ok(
            match take(program, source, &picture.stream, timeout, cancel)? {
                Some(image) => (self.remembered(image, picture.mime), true),
                None => (NO_PICTURE.as_bytes().into(), false),
            },
        )
    }

    fn remembered(&self, image: Vec<u8>, mime: &'static str) -> Arc<[u8]> {
        let mut hasher = DefaultHasher::new();
        hasher.write(&image);
        let picked = (image.len(), hasher.finish(), mime);
        // Held while encoding, so that songs that start together do not all do it.
        let mut made = lock(&self.made);
        if let Some((_, text)) = made.iter().find(|(known, _)| *known == picked) {
            return Arc::clone(text);
        }
        let (width, height) = dimensions(&image);
        let block = vorbis_picture(&image, mime, width, height);
        drop(image);
        let text: Arc<[u8]> = metadata_file(&block).into_bytes().into();
        made.push_back((picked, Arc::clone(&text)));
        while made.len() > REMEMBERED || made.iter().map(|m| m.1.len()).sum::<usize>() > BUDGET {
            made.pop_front();
        }
        text
    }
}
