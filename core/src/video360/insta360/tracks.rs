//! MP4 tracks: the video tracks, their layout and `inspect`.

use super::*;

#[derive(Default)]
pub(super) struct Mp4Tracks {
    /// The video tracks whose picture size could be read.
    pub(super) video: Vec<VideoTrack>,
    /// Every video track but cover images, readable or not: a file that declares two lenses is a
    /// one-file camera even when one of them cannot be read.
    declared_video: usize,
    pub(super) audio: bool,
}

/// The `moov` box of an MP4, found without touching `mdat`: top-level boxes are skipped by size.
/// `None` when there is none or it does not fit in the file.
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

/// Reads the track list of an MP4 without touching `mdat`.
pub(super) fn read_tracks<R: Read + Seek>(r: &mut R, len: u64) -> Option<Mp4Tracks> {
    let mut steps = 0usize;
    let h = find_moov(r, len, &mut steps)?;
    let mut out = Mp4Tracks::default();
    for k in children(r, h.content(), h.end(), len, &mut steps, 64) {
        if &k.kind == b"trak" {
            read_trak(r, &k, len, &mut steps, &mut out);
        }
    }
    Some(out)
}

fn read_trak<R: Read + Seek>(
    r: &mut R,
    trak: &BoxHdr,
    len: u64,
    steps: &mut usize,
    out: &mut Mp4Tracks,
) {
    let kids = children(r, trak.content(), trak.end(), len, steps, 32);
    let Some(mdia) = kids.iter().find(|k| &k.kind == b"mdia") else {
        return;
    };
    let kids = children(r, mdia.content(), mdia.end(), len, steps, 16);
    let Some(hdlr) = kids.iter().find(|k| &k.kind == b"hdlr") else {
        return;
    };
    // full box (4) + pre_defined (4) + handler_type (4)
    let Some(h) = read_at(r, hdlr.content(), 12, len) else {
        return;
    };
    match &h[8..12] {
        b"soun" => out.audio = true,
        b"vide" => match read_video_entry(r, &kids, len, steps) {
            VideoEntry::Cover => {}
            VideoEntry::Picture(t) => {
                out.declared_video += 1;
                out.video.push(t);
            }
            VideoEntry::Unreadable => out.declared_video += 1,
        },
        _ => {}
    }
}

/// What the sample entry of a video track says.
enum VideoEntry {
    /// A cover image, not a lens.
    Cover,
    Picture(VideoTrack),
    /// A video track whose picture size cannot be read.
    Unreadable,
}

fn read_video_entry<R: Read + Seek>(
    r: &mut R,
    mdia_kids: &[BoxHdr],
    len: u64,
    steps: &mut usize,
) -> VideoEntry {
    let entry = (|| {
        let minf = mdia_kids.iter().find(|k| &k.kind == b"minf")?;
        let kids = children(r, minf.content(), minf.end(), len, steps, 16);
        let stbl = kids.iter().find(|k| &k.kind == b"stbl")?;
        let kids = children(r, stbl.content(), stbl.end(), len, steps, 32);
        let stsd = kids.iter().find(|k| &k.kind == b"stsd")?;
        // full box (4) + entry count (4), then the first sample entry.
        box_header(r, stsd.content() + 8, stsd.end(), len)
    })();
    let Some(entry) = entry else {
        return VideoEntry::Unreadable;
    };
    // Cover images are tracks too; skip them.
    if matches!(&entry.kind, b"jpeg" | b"mjpg" | b"png ") {
        return VideoEntry::Cover;
    }
    // 6 reserved + 2 data reference index + 16 predefined/reserved, then width and height (u16 BE).
    let Some(b) = read_at(r, entry.content() + 24, 4, len) else {
        return VideoEntry::Unreadable;
    };
    let width = u32::from(u16::from_be_bytes([b[0], b[1]]));
    let height = u32::from(u16::from_be_bytes([b[2], b[3]]));
    if width > 0 && height > 0 {
        VideoEntry::Picture(VideoTrack { width, height })
    } else {
        VideoEntry::Unreadable
    }
}

/// Everything the player needs to know about an Insta360 file; `None` when `path` is not one (wrong
/// extension, unreadable, not an MP4, or neither a pair file nor carrying an Insta360 trailer).
///
/// Layout choice: a `..._00_NNN.insv` / `..._10_NNN.insv` name with fewer than two video tracks is a
/// [`Layout::PairOfFiles`]. Any other file is [`Layout::TwoTracks`] with two or more video tracks
/// (counted even when their picture size cannot be read: `video_tracks` lists only the readable ones),
/// otherwise [`Layout::SideBySide`]
/// (the LRV preview, and the best guess for a single odd-shaped track: an `.insv` is always a
/// 360-degree picture, so the caller decides what to do with `video_tracks`).
pub fn inspect(path: &Path) -> Option<InsvInfo> {
    if !is_insta360_name(path) {
        return None;
    }
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let tracks = read_tracks(&mut f, len)?;
    if is_osv_name(path) {
        // DJI Osmo 360: one MP4 with a fisheye video track per lens and no Insta360 trailer.
        let same_size =
            tracks.video.len() >= 2 && tracks.video.iter().all(|t| *t == tracks.video[0]);
        return same_size.then_some(InsvInfo {
            layout: Layout::TwoTracks,
            trailer: None,
            video_tracks: tracks.video,
            has_audio: tracks.audio,
        });
    }
    // A `_00_` name with two video tracks is a one-file camera (X4/X5 name their files the same way),
    // also when one of the two cannot be read (that lens is then reported unusable).
    let pair = pair_parts(path).filter(|_| tracks.declared_video < 2);

    let (layout, trailer, has_audio) = match pair {
        Some((is_primary, _)) => {
            let other = twin_of(path)?;
            let other_exists = other.is_file();
            let (primary, twin) = if is_primary {
                (path.to_path_buf(), other_exists.then_some(other))
            } else if other_exists {
                (other, Some(path.to_path_buf()))
            } else {
                (path.to_path_buf(), None)
            };
            let trailer = if primary == path {
                read_trailer_reader(&mut f, len)
            } else {
                read_trailer(&primary)
            };
            let audio = tracks.audio || (primary != path && has_audio_track(&primary));
            (Layout::PairOfFiles { primary, twin }, trailer, audio)
        }
        None => {
            let trailer = read_trailer_reader(&mut f, len);
            trailer.as_ref()?;
            let layout = if tracks.declared_video >= 2 {
                Layout::TwoTracks
            } else {
                Layout::SideBySide
            };
            (layout, trailer, tracks.audio)
        }
    };
    Some(InsvInfo {
        layout,
        trailer,
        video_tracks: tracks.video,
        has_audio,
    })
}

fn has_audio_track(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let Some(len) = f.metadata().ok().map(|m| m.len()) else {
        return false;
    };
    read_tracks(&mut f, len).is_some_and(|t| t.audio)
}
