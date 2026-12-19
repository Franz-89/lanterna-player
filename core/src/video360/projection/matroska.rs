//! Matroska / WebM: the EBML reader and the 360 metadata of the video track.

use super::*;

pub(super) const ID_SEGMENT: u32 = 0x1853_8067;
pub(super) const ID_SEEKHEAD: u32 = 0x114D_9B74;
pub(super) const ID_TRACKS: u32 = 0x1654_AE6B;
pub(super) const ID_CLUSTER: u32 = 0x1F43_B675;
pub(super) const ID_SEEK: u32 = 0x4DBB;
pub(super) const ID_SEEK_ID: u32 = 0x53AB;
pub(super) const ID_SEEK_POS: u32 = 0x53AC;
pub(super) const ID_TRACK_ENTRY: u32 = 0xAE;
pub(super) const ID_TRACK_TYPE: u32 = 0x83;
pub(super) const ID_VIDEO: u32 = 0xE0;
pub(super) const ID_STEREO_MODE: u32 = 0x53B8;
pub(super) const ID_PROJECTION: u32 = 0x7670;
pub(super) const ID_PROJ_TYPE: u32 = 0x7671;
pub(super) const ID_PROJ_PRIVATE: u32 = 0x7672;
pub(super) const ID_POSE_YAW: u32 = 0x7673;
pub(super) const ID_POSE_PITCH: u32 = 0x7674;
pub(super) const ID_POSE_ROLL: u32 = 0x7675;

/// An EBML element header: id (marker bits kept), data size (`None` = unknown) and header length.
#[derive(Debug, Clone, Copy)]
pub(super) struct Ebml {
    pub(super) id: u32,
    pub(super) size: Option<u64>,
    pub(super) hdr: u64,
}

/// Decodes an element header at the start of `b`.
pub(super) fn ebml_header(b: &[u8]) -> Option<Ebml> {
    let first = *b.first()?;
    let idlen = first.leading_zeros() as usize + 1;
    if idlen > 4 {
        return None;
    }
    let id = b
        .get(..idlen)?
        .iter()
        .fold(0u32, |a, v| (a << 8) | u32::from(*v));
    let s0 = *b.get(idlen)?;
    let slen = s0.leading_zeros() as usize + 1;
    if slen > 8 {
        return None;
    }
    let sb = b.get(idlen..idlen + slen)?;
    let mut size = u64::from(sb[0]) & ((1u64 << (8 - slen)) - 1);
    let mut all_ones = size == (1u64 << (8 - slen)) - 1;
    for v in &sb[1..] {
        size = (size << 8) | u64::from(*v);
        all_ones &= *v == 0xFF;
    }
    Some(Ebml {
        id,
        size: (!all_ones).then_some(size),
        hdr: (idlen + slen) as u64,
    })
}

fn ebml_at<R: Read + Seek>(r: &mut R, pos: u64, len: u64) -> Option<Ebml> {
    let n = 12.min(len.checked_sub(pos)?);
    ebml_header(&read_at(r, pos, n, len)?)
}

pub(super) fn detect_matroska<R: Read + Seek>(r: &mut R, len: u64) -> Option<Projection> {
    // The EBML header, skipped by size, then the Segment.
    let ebml = ebml_at(r, 0, len)?;
    let mut pos = ebml.hdr + ebml.size?;
    let mut seg = ebml_at(r, pos, len)?;
    while seg.id != ID_SEGMENT {
        pos = pos.checked_add(seg.hdr)?.checked_add(seg.size?)?;
        seg = ebml_at(r, pos, len)?;
    }
    let data = pos + seg.hdr;
    let end = seg.size.map_or(len, |s| data.saturating_add(s).min(len));

    let mut pos = data;
    let mut tracks_at: Option<u64> = None;
    for _ in 0..MAX_STEPS {
        let e = ebml_at(r, pos, end)?;
        if e.id == ID_CLUSTER {
            // Tracks normally comes before the clusters; when it does not, the SeekHead may say where.
            let p = tracks_at.filter(|p| *p >= data && *p < end)?;
            let t = ebml_at(r, p, end)?;
            let size = t.size.filter(|s| t.id == ID_TRACKS && *s <= MAX_TRACKS)?;
            return parse_mkv_tracks(&read_at(r, p + t.hdr, size, len)?);
        }
        let size = e.size?; // an unknown-size element other than a cluster cannot be skipped
        let content = pos + e.hdr;
        match e.id {
            ID_TRACKS if size <= MAX_TRACKS => {
                return parse_mkv_tracks(&read_at(r, content, size, len)?);
            }
            ID_TRACKS => return None,
            ID_SEEKHEAD if size <= 16 * 1024 && tracks_at.is_none() => {
                tracks_at = read_at(r, content, size, len)
                    .and_then(|b| tracks_seek_position(&b))
                    .map(|p| data + p);
            }
            _ => {}
        }
        pos = content.checked_add(size)?;
    }
    None
}

/// `SeekPosition` (relative to the segment) of the `Tracks` entry in a `SeekHead` body.
fn tracks_seek_position(body: &[u8]) -> Option<u64> {
    for (id, seek) in ebml_elements(body) {
        if id != ID_SEEK {
            continue;
        }
        let mut is_tracks = false;
        let mut at = None;
        for (id, v) in ebml_elements(seek) {
            match id {
                ID_SEEK_ID => {
                    is_tracks = v.iter().fold(0u32, |a, b| (a << 8) | u32::from(*b)) == ID_TRACKS
                }
                ID_SEEK_POS => at = Some(uint(v)),
                _ => {}
            }
        }
        if is_tracks {
            return at;
        }
    }
    None
}

/// The elements of an in-memory EBML body, as `(id, data)`; stops at anything malformed.
fn ebml_elements(buf: &[u8]) -> Vec<(u32, &[u8])> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < buf.len() && out.len() < 256 {
        let Some(e) = ebml_header(&buf[pos..]) else {
            break;
        };
        let start = pos + e.hdr as usize;
        let end = match e.size {
            Some(s) => usize::try_from(s).ok().and_then(|s| start.checked_add(s)),
            None => Some(buf.len()),
        };
        let Some(end) = end.filter(|e| *e <= buf.len()) else {
            break;
        };
        out.push((e.id, &buf[start..end]));
        pos = end;
    }
    out
}

fn uint(b: &[u8]) -> u64 {
    b.iter().take(8).fold(0u64, |a, v| (a << 8) | u64::from(*v))
}

fn float(b: &[u8]) -> Option<f64> {
    match b.len() {
        4 => Some(f64::from(f32::from_be_bytes(b.try_into().ok()?))),
        8 => Some(f64::from_be_bytes(b.try_into().ok()?)),
        _ => None,
    }
}

/// Body of a `Tracks` element: the first video track.
pub(crate) fn parse_mkv_tracks(body: &[u8]) -> Option<Projection> {
    for (id, entry) in ebml_elements(body) {
        if id != ID_TRACK_ENTRY {
            continue;
        }
        let mut video = None;
        let mut is_video = false;
        for (id, v) in ebml_elements(entry) {
            match id {
                ID_TRACK_TYPE => is_video = uint(v) == 1,
                ID_VIDEO => video = Some(v),
                _ => {}
            }
        }
        if is_video {
            return parse_mkv_video(video?);
        }
    }
    None
}

/// Body of a `Video` element.
fn parse_mkv_video(body: &[u8]) -> Option<Projection> {
    let mut stereo = StereoLayout::Mono;
    let mut kind = ProjectionKind::Flat;
    let mut private: &[u8] = &[];
    let mut pose = (0.0, 0.0, 0.0);
    for (id, v) in ebml_elements(body) {
        match id {
            ID_STEREO_MODE => {
                stereo = match uint(v) {
                    1 | 11 => StereoLayout::LeftRight,
                    2 | 3 => StereoLayout::TopBottom,
                    _ => StereoLayout::Mono,
                }
            }
            ID_PROJECTION => {
                for (id, v) in ebml_elements(v) {
                    match id {
                        ID_PROJ_TYPE => {
                            kind = match uint(v) {
                                0 => ProjectionKind::Flat,
                                1 => ProjectionKind::Equirectangular,
                                2 => ProjectionKind::Cubemap,
                                _ => ProjectionKind::Mesh,
                            }
                        }
                        ID_PROJ_PRIVATE => private = v,
                        ID_POSE_YAW => pose.0 = float(v).unwrap_or(0.0),
                        ID_POSE_PITCH => pose.1 = float(v).unwrap_or(0.0),
                        ID_POSE_ROLL => pose.2 = float(v).unwrap_or(0.0),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    let mut coverage = (360.0, 180.0);
    if kind == ProjectionKind::Equirectangular
        && let (Some(t), Some(b), Some(l), Some(r)) = (
            be32(private, 4),
            be32(private, 8),
            be32(private, 12),
            be32(private, 16),
        )
    {
        // Same bounds as the MP4 `equi` box (private data = version/flags + four 0.32 fractions).
        let frac = |a: u32, b: u32| (f64::from(a) + f64::from(b)) / 4_294_967_296.0;
        coverage = (360.0 * (1.0 - frac(l, r)), 180.0 * (1.0 - frac(t, b)));
    }
    finish(kind, stereo, pose, coverage)
}
