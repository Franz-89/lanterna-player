//! What an ID3v2 tag holds that FFmpeg, and so libmpv, does not give: every value of a text frame
//! that has several (it keeps the first), and the size of the picture. The tag stands at the head
//! of an MP3, and in a chunk of its own in an AIFF. Only the headers of the frames and the short
//! text ones are read; a tag that is broken says what was found before the fault.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

#[cfg(test)]
mod tests;

/// The longest text frame read.
const LONGEST: u32 = 64 * 1024;
/// The most text frames read take together: a tag made to fill the memory is cut there.
const TEXT: u32 = 1 << 20;
/// The most frames of a tag, or chunks of an AIFF, that are looked at.
const MOST: usize = 1000;
/// What a picture frame holds beside its picture, about: the encoding, the type of the picture and
/// of its data, and an empty description.
const AROUND_PICTURE: u64 = 14;

/// The text frames of the usual tags, by their ids from version 2.3 on and in version 2.2.
const FRAMES: [(&str, &str, &str); 9] = [
    ("TIT2", "TT2", "title"),
    ("TPE1", "TP1", "artist"),
    ("TALB", "TAL", "album"),
    ("TPE2", "TP2", "album_artist"),
    ("TCOM", "TCM", "composer"),
    ("TCON", "TCO", "genre"),
    ("TRCK", "TRK", "track"),
    ("TPOS", "TPA", "disc"),
    ("TDRC", "TYE", "date"),
];

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Id3 {
    /// The usual tags that have more than one value, with all of them.
    pub several: Vec<(&'static str, Vec<String>)>,
    /// The bytes of the picture, about, when the tag holds just one.
    pub picture: Option<u64>,
}

/// What the tag of `path` holds; nothing when there is none or it cannot be read.
pub(super) fn scan(path: &Path) -> Id3 {
    let mut found = Id3::default();
    let mut pictures = 0;
    // What is found before a fault stands.
    let _ = File::open(path).and_then(|file| {
        let mut file = BufReader::with_capacity(4096, file);
        seek_tag(&mut file)?;
        read_tag(&mut file, &mut found, &mut pictures)
    });
    if pictures != 1 {
        found.picture = None;
    }
    found
}

/// Leaves `file` at the start of its tag: its own start, or in an AIFF the data of the chunk.
fn seek_tag(file: &mut BufReader<File>) -> io::Result<()> {
    let mut head = [0; 12];
    file.read_exact(&mut head)?;
    if &head[..4] != b"FORM" || !matches!(&head[8..], b"AIFF" | b"AIFC") {
        return file.seek(SeekFrom::Start(0)).map(drop);
    }
    for _ in 0..MOST {
        let mut chunk = [0; 8];
        file.read_exact(&mut chunk)?;
        if &chunk[..4] == b"ID3 " {
            return Ok(());
        }
        let size = u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        // A chunk of an odd length has a byte of padding.
        file.seek_relative(i64::from(size) + i64::from(size & 1))?;
    }
    Err(io::ErrorKind::NotFound.into())
}

/// The bytes of a tag, past its header.
struct Body<'a> {
    file: &'a mut BufReader<File>,
    /// How many are left in the file.
    left: u64,
    /// The whole tag is unsynchronised, as versions before 2.4 do it: a zero after each 0xFF is
    /// not part of it.
    unsynced: bool,
    after_ff: bool,
}

impl Body<'_> {
    fn byte(&mut self) -> io::Result<u8> {
        loop {
            if self.left == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let mut byte = [0];
            self.file.read_exact(&mut byte)?;
            self.left -= 1;
            let stuffed = self.unsynced && self.after_ff && byte[0] == 0;
            self.after_ff = byte[0] == 0xFF;
            if !stuffed {
                return Ok(byte[0]);
            }
        }
    }

    fn bytes<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut bytes = [0; N];
        for byte in &mut bytes {
            *byte = self.byte()?;
        }
        Ok(bytes)
    }

    fn vec(&mut self, length: u32) -> io::Result<Vec<u8>> {
        (0..length).map(|_| self.byte()).collect()
    }

    fn skip(&mut self, length: u32) -> io::Result<()> {
        if self.unsynced {
            return (0..length).try_for_each(|_| self.byte().map(drop));
        }
        let length = u64::from(length);
        self.left = self
            .left
            .checked_sub(length)
            .ok_or(io::ErrorKind::UnexpectedEof)?;
        self.file.seek_relative(length as i64)
    }
}

fn read_tag(file: &mut BufReader<File>, found: &mut Id3, pictures: &mut usize) -> io::Result<()> {
    let mut head = [0; 10];
    file.read_exact(&mut head)?;
    let (version, flags) = (head[3], head[5]);
    // Version 2.2 names a compression no one defined.
    if &head[..3] != b"ID3" || !(2..=4).contains(&version) || version == 2 && flags & 0x40 != 0 {
        return Ok(());
    }
    let mut body = Body {
        file,
        left: u64::from(syncsafe([head[6], head[7], head[8], head[9]])),
        unsynced: version < 4 && flags & 0x80 != 0,
        after_ff: false,
    };
    if version > 2 && flags & 0x40 != 0 {
        let size = body.bytes()?;
        // The size of an extended header counts itself from 2.4 on.
        let rest = match version {
            3 => u32::from_be_bytes(size),
            _ => syncsafe(size).saturating_sub(4),
        };
        body.skip(rest)?;
    }
    let mut text = TEXT;
    for _ in 0..MOST {
        let (id, size, format) = if version == 2 {
            let [a, b, c, x, y, z] = body.bytes()?;
            ([a, b, c, 0], u32::from_be_bytes([0, x, y, z]), 0)
        } else {
            let id = body.bytes()?;
            let size: [u8; 4] = body.bytes()?;
            let [_, format] = body.bytes()?;
            // Some write a plain number where 2.4 wants one of seven bits a byte.
            let plain = version == 3 || size.iter().any(|&b| b >= 0x80);
            let size = match plain {
                true => u32::from_be_bytes(size),
                false => syncsafe(size),
            };
            (id, size, format)
        };
        let id = &id[..if version == 2 { 3 } else { 4 }];
        if !id.iter().all(u8::is_ascii_alphanumeric) {
            break;
        }
        if id == b"APIC" || id == b"PIC" {
            *pictures += 1;
            found.picture = Some(u64::from(size).saturating_sub(AROUND_PICTURE));
        }
        let wanted = FRAMES
            .iter()
            .find(|(new, old, _)| id == if version == 2 { old } else { new }.as_bytes())
            .or_else(|| {
                // The year of 2.3, which 2.4 took into its date.
                (id == b"TYER").then(|| &FRAMES[8])
            });
        // Compressed and encrypted frames are passed over.
        let closed = match version {
            3 => format & 0xC0,
            4 => format & 0x0C,
            _ => 0,
        };
        match wanted {
            Some(&(_, _, tag)) if closed == 0 && size <= LONGEST.min(text) => {
                text -= size;
                let data = body.vec(size)?;
                let (values, first_empty) = values(&plain_data(version, format, data));
                // `ffmpeg` gives nothing for a frame whose first value is empty.
                if values.len() > 1 || first_empty && !values.is_empty() {
                    found.several.push((tag, values));
                }
            }
            _ => body.skip(size)?,
        }
    }
    Ok(())
}

/// The data of a frame without what its flags put before and into it.
fn plain_data(version: u8, format: u8, mut data: Vec<u8>) -> Vec<u8> {
    let (group, length, unsynced) = match version {
        3 => (format & 0x20 != 0, false, false),
        4 => (format & 0x40 != 0, format & 0x01 != 0, format & 0x02 != 0),
        _ => (false, false, false),
    };
    let before = usize::from(group) + 4 * usize::from(length);
    data.drain(..before.min(data.len()));
    if unsynced {
        let mut after_ff = false;
        data.retain(|&byte| {
            let stuffed = after_ff && byte == 0;
            after_ff = byte == 0xFF;
            !stuffed
        });
    }
    data
}

/// The values of the data of a text frame (its encoding, then strings that a zero ends), and
/// whether the first string is empty. What holds a control character is what was left in the frame
/// past its end, and no value.
fn values(data: &[u8]) -> (Vec<String>, bool) {
    let Some((&encoding, text)) = data.split_first() else {
        return (Vec::new(), false);
    };
    let mut values: Vec<String> = match encoding {
        0 => text
            .split(|&b| b == 0)
            .map(|part| part.iter().map(|&b| char::from(b)).collect())
            .collect(),
        3 => text
            .split(|&b| b == 0)
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect(),
        1 | 2 => {
            let units: Vec<[u8; 2]> = text.as_chunks::<2>().0.to_vec();
            // Each string of UTF-16 may say its own order; big endian when none ever did.
            let mut little = false;
            units
                .split(|&unit| unit == [0, 0])
                .map(|mut part| {
                    if let Some((&mark, rest)) = part.split_first()
                        && matches!(mark, [0xFF, 0xFE] | [0xFE, 0xFF])
                    {
                        little = mark == [0xFF, 0xFE];
                        part = rest;
                    }
                    let unit = |&bytes: &[u8; 2]| match little {
                        true => u16::from_le_bytes(bytes),
                        false => u16::from_be_bytes(bytes),
                    };
                    let units: Vec<u16> = part.iter().map(unit).collect();
                    String::from_utf16_lossy(&units)
                })
                .collect()
        }
        _ => Vec::new(),
    };
    let first_empty = values.first().is_some_and(String::is_empty);
    // What ends the last string, and padding, leave empty ones.
    values.retain(|value| !value.is_empty() && !value.contains(char::is_control));
    (values, first_empty)
}

/// A number of seven bits a byte.
fn syncsafe(bytes: [u8; 4]) -> u32 {
    bytes
        .iter()
        .fold(0, |number, &b| number << 7 | u32::from(b & 0x7F))
}
