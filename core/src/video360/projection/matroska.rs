//! Matroska / WebM: the 360 metadata of the video track.

use super::*;
use crate::common::binary::bmff::MAX_STEPS;
use crate::common::binary::bytes::be32;
use crate::common::binary::ebml::*;
use crate::common::binary::read_at;

pub(super) const ID_VIDEO: u32 = 0xE0;
pub(super) const ID_STEREO_MODE: u32 = 0x53B8;
pub(super) const ID_PROJECTION: u32 = 0x7670;
pub(super) const ID_PROJ_TYPE: u32 = 0x7671;
pub(super) const ID_PROJ_PRIVATE: u32 = 0x7672;
pub(super) const ID_POSE_YAW: u32 = 0x7673;
pub(super) const ID_POSE_PITCH: u32 = 0x7674;
pub(super) const ID_POSE_ROLL: u32 = 0x7675;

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

/// `SeekPosition` (relative to the segment) of the `Tracks` entry in a `SeekHead` body.
fn tracks_seek_position(body: &[u8]) -> Option<u64> {
    seek_head_entries(body)
        .into_iter()
        .find_map(|(id, pos)| (id == ID_TRACKS).then_some(pos))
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
