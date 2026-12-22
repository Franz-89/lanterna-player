//! MP4 / MOV boxes: the generic box walker and the 360 metadata boxes.

use super::*;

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
    let find = |r: &mut R, parent: &BoxHdr, kind: &[u8; 4], steps: &mut usize| {
        children(r, parent.content(), parent.end(), len, steps, 32)
            .into_iter()
            .find(|k| &k.kind == kind)
    };
    let Some(mdia) = find(r, trak, b"mdia", steps) else {
        return false;
    };
    let Some(minf) = find(r, &mdia, b"minf", steps) else {
        return false;
    };
    let Some(stbl) = find(r, &minf, b"stbl", steps) else {
        return false;
    };
    let Some(stsd) = find(r, &stbl, b"stsd", steps) else {
        return false;
    };
    // full box (4) + entry count (4), then the first sample entry (78 bytes of fields, then boxes).
    let Some(entry) = box_header(r, stsd.content() + 8, stsd.end(), len) else {
        return false;
    };
    let first = entry.content() + 78;
    if entry.end() > stsd.end() || first > entry.end() {
        return false;
    }
    children(r, first, entry.end(), len, steps, 32)
        .iter()
        .any(|k| &k.kind == b"lhvC")
}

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

/// Direct children of `parent` (a box whose content is a plain list of boxes), at most `max` of them.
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
            b"mdia" if v2.is_none() => v2 = parse_mdia(r, k, len, steps),
            _ => {}
        }
    }
    v2.or(v1)
}

fn parse_mdia<R: Read + Seek>(
    r: &mut R,
    mdia: &BoxHdr,
    len: u64,
    steps: &mut usize,
) -> Option<Projection> {
    let kids = children(r, mdia.content(), mdia.end(), len, steps, 16);
    let hdlr = kids.iter().find(|k| &k.kind == b"hdlr")?;
    // full box (4) + pre_defined (4) + handler_type (4)
    let h = read_at(r, hdlr.content(), 12, len)?;
    if &h[8..12] != b"vide" {
        return None;
    }
    let minf = kids.iter().find(|k| &k.kind == b"minf")?;
    let kids = children(r, minf.content(), minf.end(), len, steps, 16);
    let stbl = kids.iter().find(|k| &k.kind == b"stbl")?;
    let kids = children(r, stbl.content(), stbl.end(), len, steps, 32);
    let stsd = kids.iter().find(|k| &k.kind == b"stsd")?;
    // full box (4) + entry count (4), then the first sample entry.
    let entry = box_header(r, stsd.content() + 8, stsd.end(), len)?;
    if entry.end() > stsd.end() {
        return None;
    }
    // A visual sample entry has 78 bytes of fields after its header; the extension boxes follow.
    let first = entry.content() + 78;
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

/// Iterates the boxes of an in-memory box list as `(type, payload)`.
fn mem_boxes(buf: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= buf.len() && out.len() < 64 {
        let Some(size) = be32(buf, pos) else { break };
        let kind: [u8; 4] = match buf[pos + 4..pos + 8].try_into() {
            Ok(k) => k,
            Err(_) => break,
        };
        let (size, hdr) = match size {
            0 => (buf.len() - pos, 8),
            1 => match buf
                .get(pos + 8..pos + 16)
                .and_then(|b| <[u8; 8]>::try_from(b).ok())
            {
                Some(b) => (
                    usize::try_from(u64::from_be_bytes(b)).unwrap_or(usize::MAX),
                    16,
                ),
                None => break,
            },
            n => (n as usize, 8),
        };
        if size < hdr || pos.checked_add(size).is_none_or(|e| e > buf.len()) {
            break;
        }
        out.push((kind, &buf[pos + hdr..pos + size]));
        pos += size;
    }
    out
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
    let proj = mem_boxes(payload)
        .into_iter()
        .find(|(k, _)| k == b"proj")?
        .1;
    let mut pose = (0.0, 0.0, 0.0);
    let mut kind = None;
    let mut coverage = (360.0, 180.0);
    for (k, p) in mem_boxes(proj) {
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

/// Value of an XMP property written either as `<name>value</name>` or `name="value"`.
fn xmp_value<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    if let Some(i) = xml.find(&open) {
        let rest = &xml[i + open.len()..];
        return Some(rest[..rest.find('<')?].trim());
    }
    let attr = format!("{name}=\"");
    let i = xml.find(&attr)?;
    let rest = &xml[i + attr.len()..];
    Some(rest[..rest.find('"')?].trim())
}

/// Parses a Google Spherical Video V1 XMP packet.
pub(crate) fn parse_xmp(xml: &str) -> Option<Projection> {
    if !xmp_value(xml, "GSpherical:Spherical")?.eq_ignore_ascii_case("true") {
        return None;
    }
    let kind = match xmp_value(xml, "GSpherical:ProjectionType") {
        Some(t) if t.eq_ignore_ascii_case("equirectangular") => ProjectionKind::Equirectangular,
        Some(t) if t.eq_ignore_ascii_case("cubemap") => ProjectionKind::Cubemap,
        Some(_) => ProjectionKind::Mesh,
        None => ProjectionKind::Equirectangular, // V1 files are equirectangular
    };
    let stereo = match xmp_value(xml, "GSpherical:StereoMode")
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("top-bottom") => StereoLayout::TopBottom,
        Some("left-right") => StereoLayout::LeftRight,
        _ => StereoLayout::Mono,
    };
    let num = |name: &str| xmp_value(xml, name).and_then(|v| v.parse::<f64>().ok());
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
