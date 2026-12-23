//! GoPro MAX `.360` files: two HEVC tracks that hold the six faces of an equi-angular cubemap.
//!
//! The camera writes one MP4 with two video tracks of 4096 x 1344 (`GoPro H.265` handlers), an AAC
//! stereo track, an ambisonic PCM track, a `GPMF` metadata track and some timecode tracks. Each video
//! track is a strip of three faces, each face 90 degrees wide with a linear (equi-angular) mapping of
//! the angle to pixels:
//!
//! | track | faces left to right | strip layout |
//! |---|---|---|
//! | 1 | left, front, right | the upright belt around the camera, column grows to the right |
//! | 2 | down, back, up | the same belt turned a quarter: column grows from the nadir over the back to the zenith, row grows towards -x |
//!
//! For a strip of height `H` the face core is `H - 32` pixels (1312 for 5.6K). The centre face is
//! `core + 32` wide (a 16 pixel margin each side); the two outer faces are `core + 64` wide and each is
//! two halves, one per lens: the halves repeat 64 pixels of the picture around the stitch line that
//! runs through the face centre. The geometry is [`EacLayout`]; the shader uses the same numbers.
//!
//! Only the 5.6K mode (4096 x 1344) is recognised. The 3K mode (2272 x 736) has the same `3 * H + 64`
//! width, but its margins and overlap were not measured on a real file, so it plays as before.
//!
//! The layout was measured on a real file by cross-checking the stitch repetition, the lens
//! boundaries and straight lines across all face borders; it is described by Paul Bourke's MAX
//! notes and the FFmpeg community recipes too, but this code is independent.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;

use crate::common::binary::bmff::{BoxHdr, Walk, all_children, find_moov, track_entry};
use crate::common::binary::read_at;

pub use geometry::{EacLayout, MARGIN, OVERLAP, TRACK_SIZE};

/// Whether `path` is named like a GoPro MAX recording. The name only says that the content is worth
/// reading: [`inspect`] decides.
pub fn is_max_name(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("360"))
}

/// What the player needs to know about a MAX file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaxInfo {
    pub layout: EacLayout,
    /// Audio tracks in file order: `(channels, is_pcm)`.
    pub audio: Vec<(u16, bool)>,
}

impl MaxInfo {
    /// 1-based index among the audio tracks of the one to play: the first with one or two channels
    /// that is not raw PCM (the AAC stereo mix), not the ambisonic track.
    pub fn stereo_audio(&self) -> Option<usize> {
        self.audio
            .iter()
            .position(|&(channels, pcm)| (1..=2).contains(&channels) && !pcm)
            .map(|i| i + 1)
    }
}

/// Sample entries of uncompressed audio (the ambisonic track is `in32`).
const PCM_ENTRIES: [[u8; 4]; 9] = [
    *b"sowt", *b"twos", *b"in24", *b"in32", *b"fl32", *b"fl64", *b"lpcm", *b"raw ", *b"ipcm",
];

/// A track as far as detection needs it.
struct Track {
    handler: [u8; 4],
    name: Vec<u8>,
    entry: [u8; 4],
    size: (u32, u32),
    channels: u16,
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Whether the file at `path` is a GoPro MAX recording in a supported mode: two video tracks of the
/// same measured size, both written by GoPro's encoder, in a file whose other tracks are GoPro's too. `None` for
/// anything else, unreadable files included.
pub fn inspect(path: &Path) -> Option<MaxInfo> {
    if !is_max_name(path) {
        return None;
    }
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    inspect_reader(&mut f, len)
}

/// [`inspect`] on any seekable source of `len` bytes (without the name check).
pub fn inspect_reader<R: Read + Seek>(r: &mut R, len: u64) -> Option<MaxInfo> {
    let tracks = read_tracks(r, len)?;
    let video: Vec<_> = tracks.iter().filter(|t| &t.handler == b"vide").collect();
    let [a, b] = video.as_slice() else {
        return None;
    };
    let gopro = |t: &Track| contains(&t.name, b"GoPro");
    // GoPro's encoder names the video tracks; its muxer names the other tracks (audio, GPMF metadata,
    // timecode) too. Both must say so.
    let others = tracks.iter().any(|t| &t.handler != b"vide" && gopro(t));
    // Both video tracks are HEVC (a same-size AVC pair labelled by someone else is not a MAX).
    let hevc = |t: &Track| matches!(&t.entry, b"hvc1" | b"hev1");
    if a.size != b.size || !gopro(a) || !gopro(b) || !hevc(a) || !hevc(b) || !others {
        return None;
    }
    let layout = EacLayout::for_track(a.size)?;
    let audio = tracks
        .iter()
        .filter(|t| &t.handler == b"soun")
        .map(|t| (t.channels, PCM_ENTRIES.contains(&t.entry)))
        .collect();
    Some(MaxInfo { layout, audio })
}

fn read_tracks<R: Read + Seek>(r: &mut R, len: u64) -> Option<Vec<Track>> {
    let mut steps = 0usize;
    let moov = find_moov(r, len, &mut steps)?;
    let mut out = Vec::new();
    for trak in all_children(r, &moov, len, &mut steps, 64)? {
        if &trak.kind == b"trak" {
            out.push(read_trak(r, &trak, len, &mut steps)?);
        }
    }
    Some(out)
}

fn read_trak<R: Read + Seek>(
    r: &mut R,
    trak: &BoxHdr,
    len: u64,
    steps: &mut usize,
) -> Option<Track> {
    let found = track_entry(r, trak, len, steps, Walk::Complete)?;
    let hdlr = found.hdlr?;
    // full box (4) + pre_defined (4) + handler type (4) + reserved (12), then the name.
    let take = hdlr.end().saturating_sub(hdlr.content()).min(64);
    let h = read_at(r, hdlr.content(), take, len)?;
    let handler: [u8; 4] = h.get(8..12)?.try_into().ok()?;
    let name = h.get(24..).unwrap_or_default().to_vec();
    let mut track = Track {
        handler,
        name,
        entry: [0; 4],
        size: (0, 0),
        channels: 0,
    };
    // The first sample entry, which lies inside `stsd`.
    let entry = found.entry?;
    track.entry = entry.kind;
    // Fields read from the entry must lie inside it.
    let field = |r: &mut R, offset: u64, n: u64| {
        let at = entry.content().checked_add(offset)?;
        (at.checked_add(n)? <= entry.end()).then(|| read_at(r, at, n, len))?
    };
    match &track.handler {
        // 6 reserved + 2 data reference index + 16, then width and height (u16 BE).
        b"vide" => {
            let b = field(r, 24, 4)?;
            track.size = (
                u32::from(u16::from_be_bytes([b[0], b[1]])),
                u32::from(u16::from_be_bytes([b[2], b[3]])),
            );
        }
        // 6 reserved + 2 data reference index + version, revision, vendor (8), then channels.
        b"soun" => {
            let b = field(r, 16, 2)?;
            track.channels = u16::from_be_bytes([b[0], b[1]]);
        }
        _ => {}
    }
    Some(track)
}

pub mod geometry;
pub(crate) mod open;

#[cfg(test)]
mod tests;
