//! The ISO base media box walker: MP4, MOV, HEIF, AVIF, JPEG XL and CR3 files are lists of boxes
//! (a 4 byte size, a 4 byte type, an optional 8 byte size, then the payload).
//!
//! Boxes are read by header with seeks, so a `moov` at the end of a large file costs a handful of
//! small reads. A size of 0 means "to the end of the parent". Limits: one walk reads at most
//! [`MAX_STEPS`] headers, every list takes a `max` of boxes from its caller, and a box that does not
//! fit in its parent ends the list.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;

use super::bytes::{be32, be64};
use super::read_at;

pub(crate) mod tables;

/// Header reads allowed per file: a damaged file cannot make a walk loop.
pub(crate) const MAX_STEPS: usize = 4096;

/// A visual sample entry has 78 bytes of fields after its header; the extension boxes follow.
pub(crate) const VISUAL_ENTRY_FIELDS: u64 = 78;

#[derive(Debug, Clone, Copy)]
pub(crate) struct BoxHdr {
    pub(crate) pos: u64,
    /// Whole box, header included.
    pub(crate) size: u64,
    pub(crate) kind: [u8; 4],
    pub(crate) hdr: u64,
}

impl BoxHdr {
    pub(crate) fn end(&self) -> u64 {
        self.pos + self.size
    }
    pub(crate) fn content(&self) -> u64 {
        self.pos + self.hdr
    }
}

/// Reads the header of the box at `pos` inside a parent ending at `end`.
pub(crate) fn box_header<R: Read + Seek>(
    r: &mut R,
    pos: u64,
    end: u64,
    len: u64,
) -> Option<BoxHdr> {
    if pos.checked_add(8)? > end {
        return None;
    }
    let b = read_at(r, pos, 8, len)?;
    let size32 = u64::from(be32(&b, 0)?);
    let kind: [u8; 4] = b[4..8].try_into().ok()?;
    let (size, hdr) = match size32 {
        0 => (end - pos, 8),
        1 => {
            let e = read_at(r, pos + 8, 8, len)?;
            (u64::from_be_bytes(e.try_into().ok()?), 16)
        }
        n => (n, 8),
    };
    // `end()` is `pos + size`: a size that overflows it would panic in debug builds.
    if size < hdr || pos.checked_add(size).is_none() {
        return None;
    }
    Some(BoxHdr {
        pos,
        size,
        kind,
        hdr,
    })
}

/// Direct children of a box whose content is a plain list of boxes (`content` to `end`), at most
/// `max` of them. A damaged box ends the list; what came before it is kept.
pub(crate) fn children<R: Read + Seek>(
    r: &mut R,
    content: u64,
    end: u64,
    len: u64,
    steps: &mut usize,
    max: usize,
) -> Vec<BoxHdr> {
    let mut out = Vec::new();
    let mut pos = content;
    while out.len() < max && *steps < MAX_STEPS {
        *steps += 1;
        let Some(h) = box_header(r, pos, end, len) else {
            break;
        };
        if h.end() > end {
            break;
        }
        pos = h.end();
        out.push(h);
    }
    out
}

/// Every child of `parent`, or `None` when the list is cut short: more boxes than `max`, the step
/// budget spent, or a damaged box before the end. For readers that accept only a complete picture.
pub(crate) fn all_children<R: Read + Seek>(
    r: &mut R,
    parent: &BoxHdr,
    len: u64,
    steps: &mut usize,
    max: usize,
) -> Option<Vec<BoxHdr>> {
    let (end, mut pos) = (parent.end(), parent.content());
    let mut out = Vec::new();
    // A box list may end with a few spare bytes, never with a box header's worth.
    while pos.checked_add(8)? <= end {
        if out.len() >= max || *steps >= MAX_STEPS {
            return None;
        }
        *steps += 1;
        let h = box_header(r, pos, end, len)?;
        if h.end() > end {
            return None;
        }
        pos = h.end();
        out.push(h);
    }
    Some(out)
}

/// Finds a complete top-level `moov` box by skipping media data.
pub(crate) fn find_moov<R: Read + Seek>(r: &mut R, len: u64, steps: &mut usize) -> Option<BoxHdr> {
    let mut pos = 0u64;
    while *steps < MAX_STEPS {
        *steps += 1;
        let h = box_header(r, pos, len, len)?;
        if &h.kind == b"moov" {
            return (h.end() <= len).then_some(h);
        }
        pos = h.end();
    }
    None
}

/// The boxes of an in-memory box list as `(type, payload)`, at most `max` of them.
pub(crate) fn mem_boxes(buf: &[u8], max: usize) -> Vec<([u8; 4], &[u8])> {
    let mut found = Vec::new();
    let mut rest = buf;
    while rest.len() >= 8 && found.len() < max {
        let kind = [rest[4], rest[5], rest[6], rest[7]];
        let (header, size) = match be32(rest, 0) {
            Some(0) => (8, rest.len() as u64),
            Some(1) => match be64(rest, 8) {
                Some(size) => (16, size),
                None => break,
            },
            Some(size) => (8, u64::from(size)),
            None => break,
        };
        let Ok(size) = usize::try_from(size) else {
            break;
        };
        if size < header || size > rest.len() {
            break;
        }
        found.push((kind, &rest[header..size]));
        rest = &rest[size..];
    }
    found
}

/// Movie duration from `mvhd`, skipping the media data even when the box follows it.
pub(crate) fn movie_duration(path: &Path) -> Option<f64> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut steps = 0;
    let moov = find_moov(&mut file, len, &mut steps)?;
    let header = children(&mut file, moov.content(), moov.end(), len, &mut steps, 64)
        .into_iter()
        .find(|h| &h.kind == b"mvhd")?;
    let pos = header.content();
    let version = read_at(&mut file, pos, 1, header.end())?[0];
    let (scale, duration) = match version {
        0 => {
            let data = read_at(&mut file, pos + 12, 8, header.end())?;
            let duration = be32(&data, 4)?;
            (
                be32(&data, 0)?,
                (duration != u32::MAX).then_some(u64::from(duration))?,
            )
        }
        1 => {
            let data = read_at(&mut file, pos + 20, 12, header.end())?;
            let duration = u64::from_be_bytes(data[4..].try_into().ok()?);
            (be32(&data, 0)?, (duration != u64::MAX).then_some(duration)?)
        }
        _ => return None,
    };
    (scale > 0 && duration > 0).then(|| duration as f64 / f64::from(scale))
}

/// How strictly a track's boxes are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Walk {
    /// A damaged or cut list ends there; what was read before it is used.
    Lenient,
    /// A cut list makes the whole track unreadable ([`all_children`]).
    Complete,
}

/// What `trak > mdia > (hdlr, minf > stbl > stsd)` says about one track.
#[derive(Debug, Clone, Default)]
pub(crate) struct TrackEntry {
    /// The `hdlr` box, when the track has one.
    pub(crate) hdlr: Option<BoxHdr>,
    /// Its handler type (`vide`, `soun`, ...).
    pub(crate) handler: Option<[u8; 4]>,
    /// The boxes of `stbl`.
    pub(crate) stbl: Vec<BoxHdr>,
    /// The first sample entry, which lies inside `stsd`.
    pub(crate) entry: Option<BoxHdr>,
}

/// Walks one `trak` to its first sample entry. `None` when the track has no `mdia` (or, with
/// [`Walk::Complete`], when any list on the way is cut). Anything else missing leaves the matching
/// field empty, so a caller that needs it can say so.
pub(crate) fn track_entry<R: Read + Seek>(
    r: &mut R,
    trak: &BoxHdr,
    len: u64,
    steps: &mut usize,
    walk: Walk,
) -> Option<TrackEntry> {
    let mut list = |r: &mut R, parent: &BoxHdr, max: usize| match walk {
        Walk::Lenient => Some(children(r, parent.content(), parent.end(), len, steps, max)),
        Walk::Complete => all_children(r, parent, len, steps, max),
    };
    let find = |kids: &[BoxHdr], kind: &[u8; 4]| kids.iter().find(|k| &k.kind == kind).copied();
    let mut out = TrackEntry::default();
    let kids = list(r, trak, 32)?;
    let mdia = find(&kids, b"mdia")?;
    let kids = list(r, &mdia, 16)?;
    out.hdlr = find(&kids, b"hdlr");
    // full box (4) + pre_defined (4) + handler_type (4)
    out.handler = out
        .hdlr
        .and_then(|h| read_at(r, h.content(), 12, len))
        .and_then(|h| h[8..12].try_into().ok());
    let Some(minf) = find(&kids, b"minf") else {
        return Some(out);
    };
    let kids = list(r, &minf, 16)?;
    let Some(stbl) = find(&kids, b"stbl") else {
        return Some(out);
    };
    out.stbl = list(r, &stbl, 32)?;
    let Some(stsd) = find(&out.stbl, b"stsd") else {
        return Some(out);
    };
    // full box (4) + entry count (4), then the sample entries; the first one is read.
    let count = read_at(r, stsd.content() + 4, 4, len).and_then(|b| be32(&b, 0));
    if count.is_none_or(|c| c == 0) {
        return Some(out);
    }
    out.entry =
        box_header(r, stsd.content() + 8, stsd.end(), len).filter(|e| e.end() <= stsd.end());
    Some(out)
}

#[cfg(test)]
mod tests;
