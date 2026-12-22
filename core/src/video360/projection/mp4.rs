//! MP4 / MOV boxes: the generic box walker and the 360 metadata boxes.

use super::*;
use crate::common::binary::bmff::{
    BoxHdr, VISUAL_ENTRY_FIELDS, Walk, children, find_moov, mem_boxes, track_entry,
};
use crate::common::binary::bytes::{be_i32, be32};
use crate::common::binary::read_at;

/// Most boxes read from the in-memory `sv3d` and `proj` lists.
const MEM_BOXES: usize = 64;

/// Whether an MP4 or MOV file holds multilayer HEVC (MV-HEVC, iPhone spatial video): a video sample
/// entry that carries an `lhvC` box next to the `hvcC` one. Only boxes are read, with the same bounds as
/// the 360 detection; anything else (other containers, damaged files) is `false`.
pub(crate) fn has_multilayer_hevc(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if !matches!(ext.as_deref(), Some("mp4" | "mov" | "m4v")) {
        return false;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let Ok(meta) = file.metadata() else {
        return false;
    };
    multilayer_in(&mut file, meta.len())
}

pub(super) fn multilayer_in<R: Read + Seek>(r: &mut R, len: u64) -> bool {
    let mut steps = 0;
    let Some(moov) = find_moov(r, len, &mut steps) else {
        return false;
    };
    let traks = children(r, moov.content(), moov.end(), len, &mut steps, 64);
    traks
        .iter()
        .filter(|k| &k.kind == b"trak")
        .any(|trak| trak_has_lhvc(r, trak, len, &mut steps))
}

fn trak_has_lhvc<R: Read + Seek>(r: &mut R, trak: &BoxHdr, len: u64, steps: &mut usize) -> bool {
    let Some(entry) = track_entry(r, trak, len, steps, Walk::Lenient).and_then(|t| t.entry) else {
        return false;
    };
    let first = entry.content() + VISUAL_ENTRY_FIELDS;
    if first > entry.end() {
        return false;
    }
    children(r, first, entry.end(), len, steps, 32)
        .iter()
        .any(|k| &k.kind == b"lhvC")
}

pub(super) fn detect_mp4<R: Read + Seek>(r: &mut R, len: u64) -> Option<Projection> {
    let mut steps = 0;
    let moov = find_moov(r, len, &mut steps)?;
    parse_moov(r, &moov, len, &mut steps)
}

fn parse_moov<R: Read + Seek>(
    r: &mut R,
    moov: &BoxHdr,
    len: u64,
    steps: &mut usize,
) -> Option<Projection> {
    let kids = children(r, moov.content(), moov.end(), len, steps, 64);
    let mut xmp = None;
    for k in &kids {
        match &k.kind {
            b"trak" => {
                if let Some(p) = parse_trak(r, k, len, steps) {
                    return Some(p);
                }
            }
            b"uuid" if xmp.is_none() => xmp = read_xmp(r, k, len),
            _ => {}
        }
    }
    xmp
}

fn read_xmp<R: Read + Seek>(r: &mut R, h: &BoxHdr, len: u64) -> Option<Projection> {
    let payload = h.size.checked_sub(h.hdr)?;
    if !(16..=MAX_SMALL_BOX).contains(&payload) {
        return None;
    }
    let data = read_at(r, h.content(), payload, len)?;
    parse_xmp_uuid(&data)
}

fn parse_trak<R: Read + Seek>(
    r: &mut R,
    trak: &BoxHdr,
    len: u64,
    steps: &mut usize,
) -> Option<Projection> {
    let kids = children(r, trak.content(), trak.end(), len, steps, 32);
    let mut v1 = None;
    let mut v2 = None;
    for k in &kids {
        match &k.kind {
            b"uuid" if v1.is_none() => v1 = read_xmp(r, k, len),
            b"mdia" if v2.is_none() => v2 = parse_video_entry(r, trak, len, steps),
            _ => {}
        }
    }
    v2.or(v1)
}

/// The `st3d` and `sv3d` boxes of the first sample entry of a video track.
fn parse_video_entry<R: Read + Seek>(
    r: &mut R,
    trak: &BoxHdr,
    len: u64,
    steps: &mut usize,
) -> Option<Projection> {
    let track = track_entry(r, trak, len, steps, Walk::Lenient)?;
    if track.handler? != *b"vide" {
        return None;
    }
    let entry = track.entry?;
    let first = entry.content() + VISUAL_ENTRY_FIELDS;
    if first > entry.end() {
        return None;
    }
    let kids = children(r, first, entry.end(), len, steps, 32);
    let mut stereo = None;
    let mut sphere = None;
    for k in &kids {
        let payload = k.size - k.hdr;
        match &k.kind {
            b"st3d" if (5..=64).contains(&payload) => {
                stereo = read_at(r, k.content(), payload, len).and_then(|b| parse_st3d(&b));
            }
            b"sv3d" if payload <= MAX_SMALL_BOX => {
                sphere = read_at(r, k.content(), payload, len).and_then(|b| parse_sv3d(&b));
            }
            _ => {}
        }
    }
    let mut p = sphere?;
    if let Some(s) = stereo {
        p.stereo = s;
    }
    Some(p)
}

/// Payload of an `st3d` box (after its header).
pub(crate) fn parse_st3d(payload: &[u8]) -> Option<StereoLayout> {
    Some(match *payload.get(4)? {
        1 => StereoLayout::TopBottom,
        2 => StereoLayout::LeftRight,
        _ => StereoLayout::Mono,
    })
}

/// Payload of an `sv3d` box (after its header): `svhd`, then `proj` with `prhd` and the projection box.
pub(crate) fn parse_sv3d(payload: &[u8]) -> Option<Projection> {
    let proj = mem_boxes(payload, MEM_BOXES)
        .into_iter()
        .find(|(k, _)| k == b"proj")?
        .1;
    let mut pose = (0.0, 0.0, 0.0);
    let mut kind = None;
    let mut coverage = (360.0, 180.0);
    for (k, p) in mem_boxes(proj, MEM_BOXES) {
        match &k {
            b"prhd" => {
                // version/flags (4) + yaw, pitch, roll as 16.16 fixed point
                let fx = |at| be_i32(p, at).map(|v| f64::from(v) / 65536.0);
                pose = (fx(4)?, fx(8)?, fx(12)?);
            }
            b"equi" => {
                kind = Some(ProjectionKind::Equirectangular);
                // version/flags (4) + top, bottom, left, right bounds as 0.32 fractions of the full
                // sphere that are cut away. All zero: the full sphere.
                if let (Some(t), Some(b), Some(l), Some(rt)) =
                    (be32(p, 4), be32(p, 8), be32(p, 12), be32(p, 16))
                {
                    let frac = |a: u32, b: u32| (f64::from(a) + f64::from(b)) / 4_294_967_296.0;
                    coverage = (360.0 * (1.0 - frac(l, rt)), 180.0 * (1.0 - frac(t, b)));
                }
            }
            b"cbmp" => kind = Some(ProjectionKind::Cubemap),
            b"mshp" => kind = Some(ProjectionKind::Mesh),
            _ => {}
        }
    }
    finish(kind?, StereoLayout::Mono, pose, coverage)
}

pub(super) const V1_UUID: [u8; 16] = [
    0xff, 0xcc, 0x82, 0x63, 0xf8, 0x55, 0x4a, 0x93, 0x88, 0x14, 0x58, 0x7a, 0x02, 0x52, 0x1f, 0xdd,
];

/// Payload of a `uuid` box (after its header): the Google V1 XMP packet, if that is what it holds.
pub(crate) fn parse_xmp_uuid(payload: &[u8]) -> Option<Projection> {
    if payload.get(..16)? != V1_UUID {
        return None;
    }
    parse_xmp(&String::from_utf8_lossy(&payload[16..]))
}

/// Parses a Google Spherical Video V1 XMP packet.
pub(crate) fn parse_xmp(xml: &str) -> Option<Projection> {
    if !crate::common::xmp::value(xml, "GSpherical:Spherical")?.eq_ignore_ascii_case("true") {
        return None;
    }
    let kind = match crate::common::xmp::value(xml, "GSpherical:ProjectionType") {
        Some(t) if t.eq_ignore_ascii_case("equirectangular") => ProjectionKind::Equirectangular,
        Some(t) if t.eq_ignore_ascii_case("cubemap") => ProjectionKind::Cubemap,
        Some(_) => ProjectionKind::Mesh,
        None => ProjectionKind::Equirectangular, // V1 files are equirectangular
    };
    let stereo = match crate::common::xmp::value(xml, "GSpherical:StereoMode")
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("top-bottom") => StereoLayout::TopBottom,
        Some("left-right") => StereoLayout::LeftRight,
        _ => StereoLayout::Mono,
    };
    let num = |name: &str| crate::common::xmp::value(xml, name).and_then(|v| v.parse::<f64>().ok());
    let pose = (
        num("GSpherical:InitialViewHeadingDegrees").unwrap_or(0.0),
        num("GSpherical:InitialViewPitchDegrees").unwrap_or(0.0),
        num("GSpherical:InitialViewRollDegrees").unwrap_or(0.0),
    );
    // A cropped panorama: the cropped area as a fraction of the full panorama.
    let ratio = |part: &str, full: &str| match (num(part), num(full)) {
        (Some(p), Some(f)) if f > 0.0 && p > 0.0 && p <= f => Some(p / f),
        _ => None,
    };
    let coverage = (
        360.0
            * ratio(
                "GSpherical:CroppedAreaImageWidthPixels",
                "GSpherical:FullPanoWidthPixels",
            )
            .unwrap_or(1.0),
        180.0
            * ratio(
                "GSpherical:CroppedAreaImageHeightPixels",
                "GSpherical:FullPanoHeightPixels",
            )
            .unwrap_or(1.0),
    );
    finish(kind, stereo, pose, coverage)
}
