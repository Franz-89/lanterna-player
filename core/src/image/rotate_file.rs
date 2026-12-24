//! Saving the turn of a JPEG photo in the file: the EXIF Orientation is changed and the pixels are
//! left alone, so the turn costs nothing in quality and any viewer shows it.
//!
//! The photo belongs to the user, so every doubt ends in "not saved" with the file as it was:
//! - the file must still be the one that was read (size and modification time), be a JPEG whose
//!   segments, scan and end of image all parse, and not be read-only;
//! - an Orientation tag that is already there is overwritten in place (two bytes);
//! - otherwise bytes are inserted into a copy next to the file, which is checked byte by byte
//!   and then takes the place of the original, keeping its attributes, ACL and streams.
//!
//! Everything after the inserted bytes moves unchanged, which keeps what counts from the header
//! offset or the end of the file: the offsets of the index of pictures (MPF, relative to its own
//! header), the lengths of Google's container and the trailer of Samsung (from the end of the file),
//! the offsets of the EXIF block (from its TIFF header). An MPF index that lies before the change
//! would keep its header while the pictures after it move, so such a file is refused. After the
//! change the index only needs the size it gives for the first picture to grow, when that size is
//! the real one (an index that says anything else is left as it is).
//!
//! An XMP `tiff:Orientation` is left as it is: our reader and mpv take the EXIF one only.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Cursor, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::SystemTime;

use super::orientation::{exif_tiff, jpeg_orientation};

#[cfg(not(windows))]
mod attributes;

/// Largest file read into memory to be checked and copied.
const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// The length field of a segment counts itself and holds 16 bits.
const MAX_SEGMENT_LENGTH: usize = 65_535;
const TAG_ORIENTATION: u16 = 0x0112;
const TIFF_SHORT: u16 = 3;
const EXIF_HEADER: &[u8] = b"Exif\0\0";
const MPF_NAME: &[u8] = b"MPF\0";
const MPF_TAG_ENTRIES: u16 = 0xB002;

/// The orientations as matrices `[a, b, c, d]` (rows `a b` and `c d`) that take a point of the
/// stored picture to the one shown, with x to the right and y down.
const MATRICES: [[i8; 4]; 8] = [
    [1, 0, 0, 1],
    [-1, 0, 0, 1],
    [-1, 0, 0, -1],
    [1, 0, 0, -1],
    [0, 1, 1, 0],
    [0, -1, 1, 0],
    [0, -1, -1, 0],
    [0, 1, -1, 0],
];
/// A quarter turn clockwise.
const QUARTER_TURN: [i8; 4] = [0, -1, 1, 0];

fn multiply(l: [i8; 4], r: [i8; 4]) -> [i8; 4] {
    [
        l[0] * r[0] + l[1] * r[2],
        l[0] * r[1] + l[1] * r[3],
        l[2] * r[0] + l[3] * r[2],
        l[2] * r[1] + l[3] * r[3],
    ]
}

/// The orientation (`1..=8`) of a picture shown as `orientation` (anything else counts as 1) and
/// then turned by `quarter_turns` clockwise. Mirrored orientations stay mirrored.
pub(crate) fn compose(orientation: u8, quarter_turns: u32) -> u8 {
    let mut shown = match orientation {
        1..=8 => MATRICES[usize::from(orientation) - 1],
        _ => MATRICES[0],
    };
    for _ in 0..quarter_turns % 4 {
        shown = multiply(QUARTER_TURN, shown);
    }
    MATRICES
        .iter()
        .position(|m| *m == shown)
        .map_or(1, |i| i as u8 + 1)
}

/// What says a file is still the one that was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileIdentity {
    len: u64,
    modified: Option<SystemTime>,
}

impl FileIdentity {
    /// The identity of the file `path` leads to (a link is followed).
    pub fn of(path: &Path) -> io::Result<Self> {
        Ok(Self::from(&fs::metadata(path)?))
    }
}

impl From<&fs::Metadata> for FileIdentity {
    fn from(meta: &fs::Metadata) -> Self {
        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
        }
    }
}

/// Why the orientation was not saved. The file is as it was in every case.
#[derive(Debug)]
pub(crate) enum SaveError {
    /// The file is not the one that was read: someone else changed it.
    Changed,
    /// The file or its folder cannot be written.
    ReadOnly,
    /// The file is not one that is safe to change.
    Refused(&'static str),
    Io(io::Error),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Changed => f.write_str("the file changed since it was read"),
            Self::ReadOnly => f.write_str("the file cannot be written"),
            Self::Refused(why) => write!(f, "not changed: {why}"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

impl From<io::Error> for SaveError {
    fn from(e: io::Error) -> Self {
        // A read-only volume or mount is as unwritable as a file without the permission.
        if matches!(
            e.kind(),
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
        ) {
            Self::ReadOnly
        } else {
            Self::Io(e)
        }
    }
}

/// What a save did to the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Saved {
    /// The file now.
    pub(crate) identity: FileIdentity,
    /// Where bytes were inserted, and how many: what lay at or after the first moved by the second.
    pub(crate) inserted_at: u64,
    pub(crate) inserted: u64,
    /// Nothing was written: the file said it already.
    pub(crate) unchanged: bool,
}

/// What `data` is, found by [`parse`].
struct Parsed {
    /// Where a new segment goes: after SOI, or after the JFIF segment when there is one.
    insert_at: usize,
    exif: Option<ExifSegment>,
    /// The payloads (`MPF\0` and the index) of the index-of-pictures segments of the headers.
    mpf: Vec<Range<usize>>,
    /// One past the end of image marker of the first picture.
    primary_end: usize,
}

struct ExifSegment {
    /// Where the length field is.
    length_at: usize,
    /// The value of the length field.
    length: usize,
    tiff_at: usize,
    tiff_len: usize,
}

fn be16(data: &[u8], at: usize) -> Option<usize> {
    let b: [u8; 2] = data.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(usize::from(u16::from_be_bytes(b)))
}

/// The marker at `pos` (fill bytes skipped): its code, the position of its `0xFF` and the one after
/// the code.
fn marker_at(data: &[u8], pos: usize) -> Option<(u8, usize, usize)> {
    if *data.get(pos)? != 0xFF {
        return None;
    }
    let mut at = pos + 1;
    while *data.get(at)? == 0xFF {
        at += 1;
    }
    let code = data[at];
    (code != 0).then_some((code, pos, at + 1))
}

/// The end of the segment whose length field is at `at` (the position after its marker).
fn segment_end(data: &[u8], at: usize) -> Result<usize, SaveError> {
    let length = be16(data, at).ok_or(SaveError::Refused("a segment is cut"))?;
    let end = at + length;
    if length < 2 || end > data.len() {
        return Err(SaveError::Refused("a segment is damaged or cut"));
    }
    Ok(end)
}

/// Walks the first picture of the JPEG `data` from its start to its end of image: every segment
/// must fit in the file, a frame must come before the scan, and the scan must end.
fn parse(data: &[u8]) -> Result<Parsed, SaveError> {
    if !data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Err(SaveError::Refused("not a JPEG"));
    }
    let mut pos = 2;
    let mut insert_at = 2;
    let mut mpf = Vec::new();
    let mut exif = None;
    let mut frame = false;
    loop {
        let (code, start, after) =
            marker_at(data, pos).ok_or(SaveError::Refused("a marker is missing"))?;
        match code {
            0x01 | 0xD0..=0xD7 => {
                pos = after;
                continue;
            }
            0xD8 => return Err(SaveError::Refused("a second start of image")),
            0xD9 => return Err(SaveError::Refused("no scan")),
            _ => {}
        }
        let end = segment_end(data, after)?;
        let payload = &data[after + 2..end];
        if code == 0xE0 && start == 2 && payload.starts_with(b"JFIF\0") {
            insert_at = end;
        }
        if code == 0xE2 && payload.starts_with(MPF_NAME) {
            mpf.push(after + 2..end);
        }
        if code == 0xE1 && exif.is_none() && payload.starts_with(EXIF_HEADER) {
            exif = Some(ExifSegment {
                length_at: after,
                length: end - after,
                tiff_at: after + 2 + EXIF_HEADER.len(),
                tiff_len: payload.len() - EXIF_HEADER.len(),
            });
        }
        if matches!(code, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            frame = true;
        }
        pos = end;
        if code == 0xDA {
            if !frame {
                return Err(SaveError::Refused("a scan without a frame"));
            }
            break;
        }
    }
    // The entropy-coded data, and the segments between the scans of a progressive picture.
    let mut i = pos;
    let primary_end = loop {
        let off = data[i..]
            .iter()
            .position(|b| *b == 0xFF)
            .ok_or(SaveError::Refused("the picture has no end"))?;
        i += off;
        let code = *data
            .get(i + 1)
            .ok_or(SaveError::Refused("the picture has no end"))?;
        match code {
            0x00 | 0x01 | 0xD0..=0xD7 => i += 2,
            0xFF => i += 1,
            0xD9 => break i + 2,
            0xD8 => return Err(SaveError::Refused("a second start of image")),
            _ => i = segment_end(data, i + 2)?,
        }
    };
    Ok(Parsed {
        insert_at,
        exif,
        mpf,
        primary_end,
    })
}

/// IFD0 of an EXIF block.
struct Ifd0 {
    big: bool,
    /// Where the entries start, in the block.
    entries_at: usize,
    count: usize,
    /// The entry of the Orientation tag, if there is one (a block holding two is refused).
    orientation: Option<usize>,
}

impl Ifd0 {
    fn u16_at(&self, tiff: &[u8], at: usize) -> Option<u16> {
        let b: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    }

    fn u16_bytes(&self, v: u16) -> [u8; 2] {
        if self.big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    }

    fn u32_bytes(&self, v: u32) -> [u8; 4] {
        if self.big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    }
}

fn read_ifd0(tiff: &[u8]) -> Result<Ifd0, SaveError> {
    const BAD: SaveError = SaveError::Refused("the EXIF block does not parse");
    let big = match tiff.get(..2) {
        Some(b"MM") => true,
        Some(b"II") => false,
        _ => return Err(BAD),
    };
    let mut ifd = Ifd0 {
        big,
        entries_at: 0,
        count: 0,
        orientation: None,
    };
    if ifd.u16_at(tiff, 2) != Some(42) {
        return Err(BAD);
    }
    let offset: [u8; 4] = tiff.get(4..8).ok_or(BAD)?.try_into().map_err(|_| BAD)?;
    let ifd0 = if big {
        u32::from_be_bytes(offset)
    } else {
        u32::from_le_bytes(offset)
    };
    let ifd0 = usize::try_from(ifd0).map_err(|_| BAD)?;
    let count = usize::from(ifd.u16_at(tiff, ifd0).ok_or(BAD)?);
    let entries_at = ifd0 + 2;
    // The entries and the offset of the next directory must be inside the block.
    if entries_at + count * 12 + 4 > tiff.len() {
        return Err(BAD);
    }
    ifd.entries_at = entries_at;
    ifd.count = count;
    for k in 0..count {
        let entry = entries_at + k * 12;
        if ifd.u16_at(tiff, entry) == Some(TAG_ORIENTATION)
            && ifd.orientation.replace(entry).is_some()
        {
            return Err(SaveError::Refused("two Orientation tags"));
        }
    }
    Ok(ifd)
}

/// Where the size the index of pictures `payload` (at `data[range]`) gives for its first picture is
/// in the file, that size and the byte order of the index.
fn mpf_first_size(data: &[u8], range: &Range<usize>) -> Option<(usize, u32, bool)> {
    let tiff_at = range.start + MPF_NAME.len();
    let tiff = data.get(tiff_at..range.end)?;
    let big = match tiff.get(..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let b: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    };
    let u32_at = |at: usize| -> Option<u32> {
        let b: [u8; 4] = tiff.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        })
    };
    if u16_at(2)? != 42 {
        return None;
    }
    let ifd = usize::try_from(u32_at(4)?).ok()?;
    for i in 0..usize::from(u16_at(ifd)?).min(64) {
        let entry = ifd + 2 + i * 12;
        if u16_at(entry)? != MPF_TAG_ENTRIES {
            continue;
        }
        // One entry is 16 bytes: its attributes, then its size.
        if u32_at(entry + 4)? < 16 {
            return None;
        }
        let size_at = usize::try_from(u32_at(entry + 8)?).ok()?.checked_add(4)?;
        return Some((tiff_at + size_at, u32_at(size_at)?, big));
    }
    None
}

/// The bytes of the indexes of pictures that a rewrite has to change, as (position in `data`, new
/// bytes), when `added` bytes are put in front of `data[tail_from..]`. An index counts its offsets
/// from its own header: before the change that header does not move while the pictures after it do,
/// so such a file is refused. After it everything moves together, and only the size an index gives
/// for the first picture, when it is the real one, has to grow.
fn mpf_patches(
    data: &[u8],
    parsed: &Parsed,
    tail_from: usize,
    added: usize,
) -> Result<Vec<(usize, [u8; 4])>, SaveError> {
    let mut patches = Vec::new();
    for range in &parsed.mpf {
        if range.start < tail_from {
            return Err(SaveError::Refused(
                "an index of pictures lies before the change",
            ));
        }
        let Some((at, size, big)) = mpf_first_size(data, range) else {
            continue;
        };
        if size as usize != parsed.primary_end {
            continue;
        }
        let new = u32::try_from(parsed.primary_end + added)
            .map_err(|_| SaveError::Refused("the first picture is too big for its index"))?;
        let bytes = if big {
            new.to_be_bytes()
        } else {
            new.to_le_bytes()
        };
        patches.push((at, bytes));
    }
    Ok(patches)
}

/// What a save has to do to the bytes.
enum Plan {
    Nothing,
    /// Two bytes at `at` change from `old` to `new`.
    InPlace {
        at: usize,
        old: [u8; 2],
        new: [u8; 2],
    },
    /// The file becomes `prefix` and then `data[tail_from..]`. Before `tail_from` the file differs
    /// from `data` in the `changed` ranges and in the bytes of `prefix` after it.
    Rewrite {
        prefix: Vec<u8>,
        tail_from: usize,
        changed: Vec<Range<usize>>,
    },
}

fn plan(data: &[u8], parsed: &Parsed, new: u8) -> Result<Plan, SaveError> {
    let Some(exif) = &parsed.exif else {
        // A picture without EXIF is upright: nothing to say for orientation 1.
        if new == 1 {
            return Ok(Plan::Nothing);
        }
        return Ok(add_exif(data, parsed.insert_at, new));
    };
    let tiff = &data[exif.tiff_at..exif.tiff_at + exif.tiff_len];
    let ifd = read_ifd0(tiff)?;
    let current = ifd.orientation.and_then(|entry| {
        let value = ifd.u16_at(tiff, entry + 8)?;
        (1..=8).contains(&value).then_some(value as u8)
    });
    if current.unwrap_or(1) == new {
        return Ok(Plan::Nothing);
    }
    match ifd.orientation {
        Some(entry) => {
            let short_one = ifd.u16_at(tiff, entry + 2) == Some(TIFF_SHORT)
                && tiff.get(entry + 4..entry + 8) == Some(&ifd.u32_bytes(1)[..]);
            if !short_one {
                return Err(SaveError::Refused("the Orientation tag is not a short"));
            }
            let at = exif.tiff_at + entry + 8;
            Ok(Plan::InPlace {
                at,
                old: [data[at], data[at + 1]],
                new: ifd.u16_bytes(u16::from(new)),
            })
        }
        None => add_tag(data, exif, tiff, &ifd, new),
    }
}

/// A minimal EXIF segment inserted at `at`.
fn add_exif(data: &[u8], at: usize, new: u8) -> Plan {
    let tiff = exif_tiff(new);
    let mut segment = vec![0xFF, 0xE1];
    segment.extend_from_slice(&((2 + EXIF_HEADER.len() + tiff.len()) as u16).to_be_bytes());
    segment.extend_from_slice(EXIF_HEADER);
    segment.extend_from_slice(&tiff);
    let mut prefix = data[..at].to_vec();
    prefix.extend_from_slice(&segment);
    Plan::Rewrite {
        prefix,
        tail_from: at,
        changed: Vec::new(),
    }
}

/// A new IFD0 (the old entries and the Orientation, in order, with the same next directory) put
/// after the block, and the header and the segment length made to say so. The old IFD0 stays where
/// it is, unused, so every offset of the block keeps its meaning.
fn add_tag(
    data: &[u8],
    exif: &ExifSegment,
    tiff: &[u8],
    ifd: &Ifd0,
    new: u8,
) -> Result<Plan, SaveError> {
    let end = exif.tiff_at + exif.tiff_len;
    let entries = &tiff[ifd.entries_at..ifd.entries_at + ifd.count * 12];
    let next = &tiff[ifd.entries_at + ifd.count * 12..ifd.entries_at + ifd.count * 12 + 4];
    let before = (0..ifd.count)
        .find(|k| ifd.u16_at(tiff, ifd.entries_at + k * 12) > Some(TAG_ORIENTATION))
        .unwrap_or(ifd.count);
    let pad = exif.tiff_len % 2;
    let mut block = vec![0u8; pad];
    block.extend_from_slice(&ifd.u16_bytes(ifd.count as u16 + 1));
    block.extend_from_slice(&entries[..before * 12]);
    block.extend_from_slice(&ifd.u16_bytes(TAG_ORIENTATION));
    block.extend_from_slice(&ifd.u16_bytes(TIFF_SHORT));
    block.extend_from_slice(&ifd.u32_bytes(1));
    block.extend_from_slice(&ifd.u16_bytes(u16::from(new)));
    block.extend_from_slice(&[0, 0]);
    block.extend_from_slice(&entries[before * 12..]);
    block.extend_from_slice(next);
    let length = exif.length + block.len();
    let new_ifd = u32::try_from(exif.tiff_len + pad)
        .map_err(|_| SaveError::Refused("the EXIF block is too big"))?;
    if length > MAX_SEGMENT_LENGTH {
        return Err(SaveError::Refused("the EXIF block is full"));
    }
    let mut prefix = data[..end].to_vec();
    prefix[exif.length_at..exif.length_at + 2].copy_from_slice(&(length as u16).to_be_bytes());
    prefix[exif.tiff_at + 4..exif.tiff_at + 8].copy_from_slice(&ifd.u32_bytes(new_ifd));
    prefix.extend_from_slice(&block);
    Ok(Plan::Rewrite {
        prefix,
        tail_from: end,
        changed: vec![
            exif.length_at..exif.length_at + 2,
            exif.tiff_at + 4..exif.tiff_at + 8,
        ],
    })
}

/// Saves `new` (`1..=8`) as the EXIF orientation of the JPEG at `path`, which must still be the
/// file `expected` describes. A link is followed and its target written. Returns what happened to
/// the bytes, or why nothing was written (the file is then as it was).
pub(crate) fn save_orientation(
    path: &Path,
    expected: FileIdentity,
    new: u8,
) -> Result<Saved, SaveError> {
    if !(1..=8).contains(&new) {
        return Err(SaveError::Refused("no such orientation"));
    }
    let real = fs::canonicalize(path)?;
    let meta = fs::metadata(&real)?;
    if !meta.is_file() {
        return Err(SaveError::Refused("not a file"));
    }
    if FileIdentity::from(&meta) != expected {
        return Err(SaveError::Changed);
    }
    if meta.permissions().readonly() {
        return Err(SaveError::ReadOnly);
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(SaveError::Refused("the file is too big"));
    }
    let data = fs::read(&real)?;
    if data.len() as u64 != meta.len() {
        return Err(SaveError::Changed);
    }
    let parsed = parse(&data)?;
    let unchanged = |inserted_at, inserted| Saved {
        identity: expected,
        inserted_at,
        inserted,
        unchanged: true,
    };
    match plan(&data, &parsed, new)? {
        Plan::Nothing => Ok(unchanged(0, 0)),
        Plan::InPlace {
            at,
            old,
            new: value,
        } => {
            write_in_place(&real, at, old, value, new)?;
            Ok(Saved {
                identity: FileIdentity::of(&real)?,
                inserted_at: 0,
                inserted: 0,
                unchanged: false,
            })
        }
        Plan::Rewrite {
            prefix,
            tail_from,
            changed,
        } => {
            let patches = mpf_patches(&data, &parsed, tail_from, prefix.len() - tail_from)?;
            let rewrite = Rewrite {
                real: &real,
                expected,
                data: &data,
                parsed: &parsed,
                prefix: &prefix,
                tail_from,
                changed: &changed,
                patches: &patches,
                orientation: new,
            };
            let identity = rewrite.run()?;
            Ok(Saved {
                identity,
                inserted_at: tail_from as u64,
                inserted: (prefix.len() - tail_from) as u64,
                unchanged: false,
            })
        }
    }
}

/// Overwrites the two bytes of the tag, then reads them and the orientation back; the old bytes
/// are put back when anything is not as it should be.
fn write_in_place(
    path: &Path,
    at: usize,
    old: [u8; 2],
    value: [u8; 2],
    orientation: u8,
) -> Result<(), SaveError> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let mut now = [0u8; 2];
    file.seek(SeekFrom::Start(at as u64))?;
    file.read_exact(&mut now)?;
    if now != old {
        return Err(SaveError::Changed);
    }
    let put = |file: &mut File, bytes: &[u8; 2]| -> io::Result<()> {
        file.seek(SeekFrom::Start(at as u64))?;
        file.write_all(bytes)?;
        file.sync_data()
    };
    let written = put(&mut file, &value).and_then(|()| {
        let mut back = [0u8; 2];
        file.seek(SeekFrom::Start(at as u64))?;
        file.read_exact(&mut back)?;
        if back == value {
            Ok(())
        } else {
            Err(io::Error::other("the bytes written do not read back"))
        }
    });
    let read_back = || {
        File::open(path)
            .map(|f| jpeg_orientation(&mut BufReader::new(f)) == orientation)
            .unwrap_or(false)
    };
    if let Err(e) = written {
        let _ = put(&mut file, &old);
        return Err(e.into());
    }
    drop(file);
    if !read_back() {
        if let Ok(mut file) = OpenOptions::new().write(true).open(path) {
            let _ = put(&mut file, &old);
        }
        return Err(SaveError::Io(io::Error::other(
            "the orientation does not read back",
        )));
    }
    Ok(())
}

/// A save that makes a copy with bytes inserted and puts it in the place of the file.
struct Rewrite<'a> {
    real: &'a Path,
    expected: FileIdentity,
    data: &'a [u8],
    parsed: &'a Parsed,
    prefix: &'a [u8],
    tail_from: usize,
    changed: &'a [Range<usize>],
    /// Bytes of the part after `tail_from` that change too: (position in `data`, new bytes), sorted.
    patches: &'a [(usize, [u8; 4])],
    orientation: u8,
}

impl Rewrite<'_> {
    fn run(&self) -> Result<FileIdentity, SaveError> {
        let temporary = temporary_path(self.real, "rotating");
        let made = self
            .write_checked(&temporary)
            .and_then(|()| install(self.real, &temporary, self.expected));
        if let Err(e) = made {
            let _ = fs::remove_file(&temporary);
            return Err(e);
        }
        let identity = FileIdentity::of(self.real)?;
        let len = self.prefix.len() + self.data.len() - self.tail_from;
        let reads_back = File::open(self.real)
            .map(|f| jpeg_orientation(&mut BufReader::new(f)) == self.orientation)
            .unwrap_or(false);
        if identity.len != len as u64 || !reads_back {
            return Err(SaveError::Io(io::Error::other(
                "the file replaced does not read back",
            )));
        }
        Ok(identity)
    }

    /// The part of the file after the inserted bytes, in pieces: the original's, and the patched
    /// bytes of the indexes of pictures.
    fn tail_pieces(&self) -> Vec<&[u8]> {
        let mut pieces = Vec::new();
        let mut from = self.tail_from;
        for (at, bytes) in self.patches {
            pieces.push(&self.data[from..*at]);
            pieces.push(&bytes[..]);
            from = at + bytes.len();
        }
        pieces.push(&self.data[from..]);
        pieces
    }

    fn write_checked(&self, temporary: &Path) -> Result<(), SaveError> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(temporary)?;
        file.write_all(self.prefix)?;
        for piece in self.tail_pieces() {
            file.write_all(piece)?;
        }
        file.sync_all()?;
        drop(file);
        self.check(&fs::read(temporary)?)
    }

    /// The copy is the original with the planned bytes and nothing else, and parses as a JPEG that
    /// says the new orientation.
    fn check(&self, written: &[u8]) -> Result<(), SaveError> {
        let wrong = |why: &'static str| SaveError::Io(io::Error::other(why));
        let prefix_len = self.prefix.len();
        if written.len() != prefix_len + self.data.len() - self.tail_from {
            return Err(wrong("the copy has another length"));
        }
        let tail: Vec<u8> = self.tail_pieces().concat();
        if written[..prefix_len] != *self.prefix || written[prefix_len..] != tail[..] {
            return Err(wrong("the copy is not what was written"));
        }
        let moved = (0..self.tail_from).any(|i| {
            self.prefix[i] != self.data[i] && !self.changed.iter().any(|r| r.contains(&i))
        });
        if moved {
            return Err(wrong("the copy changes more than planned"));
        }
        let parsed = parse(written)?;
        let added = prefix_len - self.tail_from;
        if parsed.primary_end != self.parsed.primary_end + added {
            return Err(wrong("the picture of the copy has another end"));
        }
        if jpeg_orientation(&mut Cursor::new(written)) != self.orientation {
            return Err(wrong("the copy does not say the orientation"));
        }
        Ok(())
    }
}

/// Puts the finished, checked copy `temporary` in the place of the file `real`, which must still
/// be the one `expected` describes (the last look before it is replaced). The copy takes over the
/// attributes of the file.
pub(crate) fn install(
    real: &Path,
    temporary: &Path,
    expected: FileIdentity,
) -> Result<(), SaveError> {
    #[cfg(not(windows))]
    attributes::carry_over(real, temporary)?;
    if FileIdentity::of(real)? != expected {
        return Err(SaveError::Changed);
    }
    replace(real, temporary)
}

/// A name for the copy, in the folder of the file: hidden, and no picture's. `purpose` is the part
/// of the name that says what the copy is for.
pub(crate) fn temporary_path(real: &Path, purpose: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let name = real
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let unique = NEXT.fetch_add(1, Ordering::Relaxed);
    real.with_file_name(format!(
        ".{name}.{}-{unique}.{purpose}.tmp",
        std::process::id()
    ))
}

/// Puts `temporary` in the place of `original`, which keeps its attributes, ACL and streams.
#[cfg(windows)]
#[allow(unsafe_code)]
fn replace(original: &Path, temporary: &Path) -> Result<(), SaveError> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{REPLACEFILE_WRITE_THROUGH, ReplaceFileW};
    use windows::core::PCWSTR;

    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain([0]).collect() };
    let (original_w, temporary_w) = (wide(original), wide(temporary));
    // SAFETY: both are NUL-terminated and outlive the call; the backup name is null (none).
    let replaced = unsafe {
        ReplaceFileW(
            PCWSTR(original_w.as_ptr()),
            PCWSTR(temporary_w.as_ptr()),
            PCWSTR::null(),
            REPLACEFILE_WRITE_THROUGH,
            None,
            None,
        )
    };
    let Err(e) = replaced else {
        return Ok(());
    };
    // Without a backup name the system may fail after it removed the original, leaving the
    // finished copy under its own name: the copy is complete and checked, so it is put there.
    if !original.exists() && temporary.exists() && fs::rename(temporary, original).is_ok() {
        return Ok(());
    }
    let code = (e.code().0 as u32 & 0xFFFF) as i32;
    Err(io::Error::from_raw_os_error(code).into())
}

#[cfg(not(windows))]
fn replace(original: &Path, temporary: &Path) -> Result<(), SaveError> {
    // The attributes, owner, ACL and extended attributes were carried over by `attributes`; the mode
    // is the last word.
    fs::set_permissions(temporary, fs::metadata(original)?.permissions())?;
    fs::rename(temporary, original)?;
    Ok(())
}

#[cfg(test)]
mod tests;
