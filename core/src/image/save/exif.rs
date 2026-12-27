//! The EXIF block of the saved picture: the block of the original with what is no longer true
//! changed where it lies. Nothing moves, so every offset of the block, the maker note's included,
//! keeps its meaning.
//!
//! - Orientation becomes 1, because the pixels are turned upright.
//! - The size fields (image size of IFD0, pixel dimensions of the EXIF IFD) say the new size.
//! - Where the subject is (SubjectArea, SubjectLocation) is taken out when the geometry changes: it
//!   is a place in the old pixels.
//! - The embedded thumbnail is zeroed, cut off when it ends the block, and no IFD points to it.
//! - The content identifier of an iPhone's maker note (what ties a photo to its Live Photo clip) is
//!   taken out of the note.
//!
//! The bytes come from a file nobody vouches for: every read and write is bounded by the block,
//! and anything that does not fit is [`Problem::Damaged`], never a panic.

use crate::common::binary::bytes::Endian;

const TAG_IMAGE_WIDTH: u16 = 0x0100;
const TAG_IMAGE_LENGTH: u16 = 0x0101;
const TAG_ORIENTATION: u16 = 0x0112;
const TAG_EXIF_IFD: u16 = 0x8769;
const TAG_PIXEL_X: u16 = 0xA002;
const TAG_PIXEL_Y: u16 = 0xA003;
const TAG_MAKER_NOTE: u16 = 0x927C;
const TAG_SUBJECT_AREA: u16 = 0x9214;
const TAG_SUBJECT_LOCATION: u16 = 0xA214;
const TAG_FOCAL_X: u16 = 0xA20E;
const TAG_FOCAL_Y: u16 = 0xA20F;
const TAG_INTEROP_IFD: u16 = 0xA005;
const TAG_RELATED_WIDTH: u16 = 0x1001;
const TAG_RELATED_LENGTH: u16 = 0x1002;
const TAG_STRIP_OFFSETS: u16 = 0x0111;
const TAG_STRIP_BYTES: u16 = 0x0117;
const TAG_THUMBNAIL_OFFSET: u16 = 0x0201;
const TAG_THUMBNAIL_LENGTH: u16 = 0x0202;
const TYPE_SHORT: u16 = 3;
const TYPE_LONG: u16 = 4;
const TYPE_RATIONAL: u16 = 5;
const APPLE_NOTE: &[u8] = b"Apple iOS\0";
const APPLE_CONTENT_ID: u16 = 0x0011;
/// The most an EXIF segment of a JPEG can hold after its header.
pub(in crate::image) const MAX_JPEG_EXIF: usize = 65_535 - 2 - 6;
/// Largest block taken in; the readers of the files stop at the same size.
const MAX_BLOCK: usize = 16 * 1024 * 1024;

/// Why the block of the original is not used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Problem {
    /// It does not parse, or what it says does not fit the block.
    Damaged,
}

type Result<T> = std::result::Result<T, Problem>;

struct Entry {
    /// Where the 12 bytes of the entry start.
    at: usize,
    tag: u16,
    kind: u16,
    count: u32,
}

struct Block {
    bytes: Vec<u8>,
    order: Endian,
}

impl Block {
    fn u16_at(&self, at: usize) -> Result<u16> {
        self.order.u16(&self.bytes, at).ok_or(Problem::Damaged)
    }

    fn u32_at(&self, at: usize) -> Result<u32> {
        self.order.u32(&self.bytes, at).ok_or(Problem::Damaged)
    }

    fn put(&mut self, at: usize, bytes: &[u8]) -> Result<()> {
        let end = at.checked_add(bytes.len()).ok_or(Problem::Damaged)?;
        self.bytes
            .get_mut(at..end)
            .ok_or(Problem::Damaged)?
            .copy_from_slice(bytes);
        Ok(())
    }

    fn put_u16(&mut self, at: usize, v: u16) -> Result<()> {
        self.put(at, &self.order.u16_bytes(v))
    }

    fn put_u32(&mut self, at: usize, v: u32) -> Result<()> {
        self.put(at, &self.order.u32_bytes(v))
    }

    fn zero(&mut self, at: usize, len: usize) -> Result<()> {
        let end = at.checked_add(len).ok_or(Problem::Damaged)?;
        self.bytes.get_mut(at..end).ok_or(Problem::Damaged)?.fill(0);
        Ok(())
    }

    /// The entries of the IFD at `at`, and where the offset of the next IFD is.
    fn ifd(&self, at: usize) -> Result<(Vec<Entry>, usize)> {
        let count = usize::from(self.u16_at(at)?);
        let next = at + 2 + count * 12;
        if next + 4 > self.bytes.len() {
            return Err(Problem::Damaged);
        }
        let entries = (0..count)
            .map(|i| {
                let entry = at + 2 + i * 12;
                Ok(Entry {
                    at: entry,
                    tag: self.u16_at(entry)?,
                    kind: self.u16_at(entry + 2)?,
                    count: self.u32_at(entry + 4)?,
                })
            })
            .collect::<Result<_>>()?;
        Ok((entries, next))
    }

    /// The one number of an entry that holds a SHORT or a LONG, and where it is.
    fn single(&self, e: &Entry) -> Result<(u32, usize)> {
        let at = e.at + 8;
        match (e.kind, e.count) {
            (TYPE_SHORT, 1) => Ok((u32::from(self.u16_at(at)?), at)),
            (TYPE_LONG, 1) => Ok((self.u32_at(at)?, at)),
            _ => Err(Problem::Damaged),
        }
    }

    /// Writes `value` over the one number of the entry, as the entry holds it.
    fn set_single(&mut self, e: &Entry, value: u32) -> Result<()> {
        let at = e.at + 8;
        match (e.kind, e.count) {
            (TYPE_SHORT, 1) => {
                self.put_u16(at, u16::try_from(value).map_err(|_| Problem::Damaged)?)
            }
            (TYPE_LONG, 1) => self.put_u32(at, value),
            _ => Err(Problem::Damaged),
        }
    }

    /// Where the value of the entry lies and how long it is, inside the block.
    fn value(&self, e: &Entry) -> Result<(usize, usize)> {
        let unit = match e.kind {
            1 | 2 | 6 | 7 => 1usize,
            3 | 8 => 2,
            4 | 9 | 11 => 4,
            5 | 10 | 12 => 8,
            _ => return Ok((e.at + 8, 0)),
        };
        let len = unit
            .checked_mul(usize::try_from(e.count).map_err(|_| Problem::Damaged)?)
            .ok_or(Problem::Damaged)?;
        let at = if len <= 4 {
            e.at + 8
        } else {
            usize::try_from(self.u32_at(e.at + 8)?).map_err(|_| Problem::Damaged)?
        };
        let end = at.checked_add(len).ok_or(Problem::Damaged)?;
        if end > self.bytes.len() {
            return Err(Problem::Damaged);
        }
        Ok((at, len))
    }
}

/// The block for a picture of `size` (width, height) made from `original`, a TIFF payload with or
/// without the `Exif\0\0` header, when the geometry of the picture is not the old one's.
pub(super) fn for_new_picture(original: &[u8], size: (u32, u32)) -> Result<Vec<u8>> {
    build(original, size, false)
}

/// Like [`for_new_picture`] for a picture that has the geometry of the old one: the place of the
/// subject stays.
pub(super) fn for_same_geometry(original: &[u8], size: (u32, u32)) -> Result<Vec<u8>> {
    build(original, size, true)
}

/// What the EXIF IFD says in pixels, brought from a picture of `from` to the same picture made
/// `to`: where the subject is, how many pixels go in a unit of the sensor and the size the
/// interoperability IFD relates to. What is not as it should be is left as it was.
pub(super) fn scale_places(block: &mut Vec<u8>, from: (u32, u32), to: (u32, u32)) {
    let Some(order) = Endian::of_tiff(block) else {
        return;
    };
    let mut made = Block {
        bytes: std::mem::take(block),
        order,
    };
    let _ = scale_places_of(&mut made, from, to);
    *block = made.bytes;
}

fn scale_places_of(block: &mut Block, from: (u32, u32), to: (u32, u32)) -> Result<()> {
    let ifd0 = usize::try_from(block.u32_at(4)?).map_err(|_| Problem::Damaged)?;
    let Some(pointer) = block
        .ifd(ifd0)?
        .0
        .into_iter()
        .find(|e| e.tag == TAG_EXIF_IFD)
    else {
        return Ok(());
    };
    let at = usize::try_from(block.single(&pointer)?.0).map_err(|_| Problem::Damaged)?;
    for e in block.ifd(at)?.0 {
        match e.tag {
            TAG_SUBJECT_AREA | TAG_SUBJECT_LOCATION if e.kind == TYPE_SHORT && e.count <= 4 => {
                let (start, _) = block.value(&e)?;
                // A point, a circle (its width comes third) or a rectangle (width, then height).
                for i in 0..e.count as usize {
                    let (old, new) = if i.is_multiple_of(2) {
                        (from.0, to.0)
                    } else {
                        (from.1, to.1)
                    };
                    let value = u64::from(block.u16_at(start + 2 * i)?);
                    let value = (value * u64::from(new) + u64::from(old) / 2) / u64::from(old);
                    block.put_u16(start + 2 * i, value.min(u64::from(u16::MAX)) as u16)?;
                }
            }
            TAG_FOCAL_X => scale_rational(block, &e, from.0, to.0)?,
            TAG_FOCAL_Y => scale_rational(block, &e, from.1, to.1)?,
            TAG_INTEROP_IFD => {
                let at = usize::try_from(block.single(&e)?.0).map_err(|_| Problem::Damaged)?;
                for e in block.ifd(at)?.0 {
                    match e.tag {
                        TAG_RELATED_WIDTH => block.set_single(&e, to.0)?,
                        TAG_RELATED_LENGTH => block.set_single(&e, to.1)?,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// The fraction of the entry times `new / old`, in the same two numbers of 32 bits.
fn scale_rational(block: &mut Block, e: &Entry, old: u32, new: u32) -> Result<()> {
    if e.kind != TYPE_RATIONAL || e.count != 1 {
        return Ok(());
    }
    let (at, _) = block.value(e)?;
    let mut above = u64::from(block.u32_at(at)?) * u64::from(new);
    let mut below = u64::from(block.u32_at(at + 4)?) * u64::from(old);
    let (mut a, mut b) = (above, below);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    if a > 1 {
        (above, below) = (above / a, below / a);
    }
    // Still too long: both lose their last bits, which the fraction does not miss.
    while above.max(below) > u64::from(u32::MAX) {
        (above, below) = (above >> 1, below >> 1);
    }
    block.put_u32(at, above as u32)?;
    block.put_u32(at + 4, below as u32)
}

fn build(original: &[u8], size: (u32, u32), same_geometry: bool) -> Result<Vec<u8>> {
    let tiff = original.strip_prefix(b"Exif\0\0").unwrap_or(original);
    if tiff.len() < 8 || tiff.len() > MAX_BLOCK {
        return Err(Problem::Damaged);
    }
    let order = Endian::of_tiff(tiff).ok_or(Problem::Damaged)?;
    let mut block = Block {
        bytes: tiff.to_vec(),
        order,
    };
    if block.u16_at(2)? != 42 {
        return Err(Problem::Damaged);
    }
    let ifd0 = usize::try_from(block.u32_at(4)?).map_err(|_| Problem::Damaged)?;
    let (entries, next) = block.ifd(ifd0)?;
    let mut exif_ifd = None;
    for e in &entries {
        match e.tag {
            TAG_ORIENTATION => block.set_single(e, 1)?,
            TAG_IMAGE_WIDTH => block.set_single(e, size.0)?,
            TAG_IMAGE_LENGTH => block.set_single(e, size.1)?,
            TAG_EXIF_IFD => {
                exif_ifd = Some(usize::try_from(block.single(e)?.0).map_err(|_| Problem::Damaged)?)
            }
            _ => {}
        }
    }
    if let Some(at) = exif_ifd {
        patch_exif_ifd(&mut block, at, size)?;
        if !same_geometry {
            for tag in [TAG_SUBJECT_AREA, TAG_SUBJECT_LOCATION] {
                remove_entry(&mut block, at, tag)?;
            }
        }
    }
    if let Some(cut) = drop_thumbnail(&mut block, next)? {
        block.bytes.truncate(cut);
    }
    // Everything the entries point to must still be inside the block.
    for ifd in [Some(ifd0), exif_ifd].into_iter().flatten() {
        for e in &block.ifd(ifd)?.0 {
            block.value(e)?;
        }
    }
    Ok(block.bytes)
}

/// The size fields and the maker note of the EXIF IFD at `at`.
fn patch_exif_ifd(block: &mut Block, at: usize, size: (u32, u32)) -> Result<()> {
    let (entries, _) = block.ifd(at)?;
    for e in &entries {
        match e.tag {
            TAG_PIXEL_X => block.set_single(e, size.0)?,
            TAG_PIXEL_Y => block.set_single(e, size.1)?,
            TAG_MAKER_NOTE => {
                let (note, len) = block.value(e)?;
                if block.bytes[note..note + len].starts_with(APPLE_NOTE) {
                    // A note that cannot be followed is left alone: it only holds what the camera
                    // thought.
                    let _ = drop_apple_identifier(block, note, len);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Takes the entry `tag` out of the IFD at `at`: the entries after it move up, the vacated bytes
/// are zeroed and the count goes down. The value it pointed to stays where it is, unused.
fn remove_entry(block: &mut Block, at: usize, tag: u16) -> Result<()> {
    let (entries, next) = block.ifd(at)?;
    let Some(index) = entries.iter().position(|e| e.tag == tag) else {
        return Ok(());
    };
    let first_after = entries[index].at + 12;
    let moved = block.bytes[first_after..next + 4].to_vec();
    block.put(entries[index].at, &moved)?;
    block.zero(entries[index].at + moved.len(), 12)?;
    let count = block.u16_at(at)? - 1;
    block.put_u16(at, count)
}

/// Takes the content identifier out of the Apple maker note at `note` (its entries and offsets
/// count from the start of the note): the entry goes, the entries after it move up, and the text
/// is zeroed.
fn drop_apple_identifier(block: &mut Block, note: usize, len: usize) -> Result<()> {
    let order_at = note + APPLE_NOTE.len() + 2;
    let order = block
        .bytes
        .get(order_at..)
        .and_then(Endian::of_tiff)
        .ok_or(Problem::Damaged)?;
    // The note has its own byte order.
    let own = Block {
        bytes: block.bytes[note..note + len].to_vec(),
        order,
    };
    let ifd = order_at + 2 - note;
    let (entries, next) = own.ifd(ifd)?;
    let Some(index) = entries.iter().position(|e| e.tag == APPLE_CONTENT_ID) else {
        return Ok(());
    };
    let found = &entries[index];
    // The text, when it lies outside the entry.
    let text = if found.kind == 2 && found.count > 4 {
        let at = usize::try_from(own.u32_at(found.at + 8)?).map_err(|_| Problem::Damaged)?;
        let end = at
            .checked_add(found.count as usize)
            .ok_or(Problem::Damaged)?;
        (end <= len).then_some((at, found.count as usize))
    } else {
        None
    };
    let first_after = found.at + 12;
    let tail_end = next + 4;
    let moved = own.bytes[first_after..tail_end].to_vec();
    let count_at = note + ifd;
    let from = note + found.at;
    block.put(from, &moved)?;
    block.zero(from + moved.len(), 12)?;
    let count = own.u16_at(ifd)? - 1;
    block.put(count_at, &order.u16_bytes(count))?;
    if let Some((at, n)) = text {
        block.zero(note + at, n)?;
    }
    Ok(())
}

/// Zeroes the thumbnail IFD1 (at the offset stored at `next`) describes and unlinks it. Returns
/// where the block can be cut when the thumbnail ends it.
fn drop_thumbnail(block: &mut Block, next: usize) -> Result<Option<usize>> {
    let ifd1 = usize::try_from(block.u32_at(next)?).map_err(|_| Problem::Damaged)?;
    if ifd1 == 0 {
        return Ok(None);
    }
    block.put_u32(next, 0)?;
    // A thumbnail that cannot be located is only unlinked.
    let Ok((entries, _)) = block.ifd(ifd1) else {
        return Ok(None);
    };
    let number = |block: &Block, tag: u16| {
        entries
            .iter()
            .find(|e| e.tag == tag)
            .and_then(|e| block.single(e).ok())
            .map(|(v, _)| v as usize)
    };
    let mut cut = None;
    for (start, length) in [
        (TAG_THUMBNAIL_OFFSET, TAG_THUMBNAIL_LENGTH),
        (TAG_STRIP_OFFSETS, TAG_STRIP_BYTES),
    ] {
        let (Some(at), Some(len)) = (number(block, start), number(block, length)) else {
            continue;
        };
        if at
            .checked_add(len)
            .is_some_and(|end| end <= block.bytes.len())
            && len > 0
        {
            block.zero(at, len)?;
            if at + len == block.bytes.len() && at > 8 {
                cut = Some(at);
            }
        }
    }
    Ok(cut)
}
