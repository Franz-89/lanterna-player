//! Matroska / WebM: the EBML reader and the 360 metadata of the video track.

use super::*;

pub(crate) const ID_EBML: u32 = 0x1A45_DFA3;
pub(crate) const ID_SEGMENT: u32 = 0x1853_8067;
pub(crate) const ID_SEEKHEAD: u32 = 0x114D_9B74;
pub(crate) const ID_INFO: u32 = 0x1549_A966;
pub(crate) const ID_TIMESTAMP_SCALE: u32 = 0x002A_D7B1;
pub(crate) const ID_DURATION: u32 = 0x4489;
pub(crate) const ID_TRACKS: u32 = 0x1654_AE6B;
pub(crate) const ID_CUES: u32 = 0x1C53_BB6B;
pub(crate) const ID_CLUSTER: u32 = 0x1F43_B675;
pub(crate) const ID_SEEK: u32 = 0x4DBB;
pub(crate) const ID_SEEK_ID: u32 = 0x53AB;
pub(crate) const ID_SEEK_POS: u32 = 0x53AC;
pub(crate) const ID_TRACK_ENTRY: u32 = 0xAE;
pub(crate) const ID_TRACK_NUMBER: u32 = 0xD7;
pub(crate) const ID_TRACK_TYPE: u32 = 0x83;
pub(crate) const ID_FLAG_ENABLED: u32 = 0xB9;
pub(crate) const ID_CODEC_ID: u32 = 0x86;
pub(crate) const ID_CODEC_PRIVATE: u32 = 0x63A2;
pub(crate) const ID_CUE_POINT: u32 = 0xBB;
pub(crate) const ID_CUE_TIME: u32 = 0xB3;
pub(crate) const ID_CUE_TRACK_POSITIONS: u32 = 0xB7;
pub(crate) const ID_CUE_TRACK: u32 = 0xF7;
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
pub(crate) struct Ebml {
    pub(crate) id: u32,
    pub(crate) size: Option<u64>,
    pub(crate) hdr: u64,
}

/// Decodes an element header at the start of `b`.
pub(crate) fn ebml_header(b: &[u8]) -> Option<Ebml> {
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

pub(crate) fn ebml_at<R: Read + Seek>(r: &mut R, pos: u64, len: u64) -> Option<Ebml> {
    let n = 12.min(len.checked_sub(pos)?);
    ebml_header(&read_at(r, pos, n, len)?)
}

/// Skips the EBML header and locates the Matroska `Segment`: `(data_start, end, declared_size)`.
pub(crate) fn find_segment<R: Read + Seek>(r: &mut R, len: u64) -> Option<(u64, u64, Option<u64>)> {
    let ebml = ebml_at(r, 0, len)?;
    if ebml.id != ID_EBML {
        return None;
    }
    let mut pos = ebml.hdr.checked_add(ebml.size?)?;
    let mut seg = ebml_at(r, pos, len)?;
    for _ in 0..MAX_STEPS {
        if seg.id == ID_SEGMENT {
            let data = pos.checked_add(seg.hdr)?;
            let end = seg.size.map_or(len, |s| data.saturating_add(s).min(len));
            return Some((data, end, seg.size));
        }
        pos = pos.checked_add(seg.hdr)?.checked_add(seg.size?)?;
        seg = ebml_at(r, pos, len)?;
    }
    None
}

pub(super) fn detect_matroska<R: Read + Seek>(r: &mut R, len: u64) -> Option<Projection> {
    let (data, end, _) = find_segment(r, len)?;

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
                    .and_then(|p| data.checked_add(p));
            }
            _ => {}
        }
        pos = content.checked_add(size)?;
    }
    None
}

/// `(SeekID, SeekPosition)` pairs from a `SeekHead` body.
pub(crate) fn seek_head_entries(body: &[u8]) -> Vec<(u32, u64)> {
    let mut out = Vec::new();
    for (id, seek) in ebml_elements(body) {
        if id != ID_SEEK {
            continue;
        }
        let mut seek_id = None;
        let mut at = None;
        for (id, v) in ebml_elements(seek) {
            match id {
                ID_SEEK_ID if (1..=4).contains(&v.len()) => {
                    seek_id = Some(v.iter().fold(0u32, |a, b| (a << 8) | u32::from(*b)));
                }
                ID_SEEK_POS if v.len() <= 8 => at = Some(uint(v)),
                _ => {}
            }
        }
        if let (Some(id), Some(pos)) = (seek_id, at) {
            out.push((id, pos));
        }
    }
    out
}

/// `SeekPosition` (relative to the segment) of the `Tracks` entry in a `SeekHead` body.
fn tracks_seek_position(body: &[u8]) -> Option<u64> {
    seek_head_entries(body)
        .into_iter()
        .find_map(|(id, pos)| (id == ID_TRACKS).then_some(pos))
}

/// Iterator over the elements of an in-memory EBML body; stops on anything malformed.
pub(crate) struct EbmlIter<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Iterator for EbmlIter<'a> {
    type Item = (u32, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        if self.pos >= self.buf.len() {
            return None;
        }
        let e = ebml_header(&self.buf[self.pos..])?;
        let start = self.pos.checked_add(usize::try_from(e.hdr).ok()?)?;
        let end = match e.size {
            Some(s) => usize::try_from(s).ok().and_then(|s| start.checked_add(s)),
            None => Some(self.buf.len()),
        }?;
        if end > self.buf.len() || end <= self.pos {
            return None;
        }
        self.pos = end;
        Some((e.id, &self.buf[start..end]))
    }
}

pub(crate) fn ebml_iter(buf: &[u8]) -> EbmlIter<'_> {
    EbmlIter { buf, pos: 0 }
}

/// The elements of an in-memory EBML body, as `(id, data)`; stops at anything malformed or at 256.
fn ebml_elements(buf: &[u8]) -> Vec<(u32, &[u8])> {
    ebml_iter(buf).take(256).collect()
}

pub(crate) fn uint(b: &[u8]) -> u64 {
    b.iter().take(8).fold(0u64, |a, v| (a << 8) | u64::from(*v))
}

pub(crate) fn float(b: &[u8]) -> Option<f64> {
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
