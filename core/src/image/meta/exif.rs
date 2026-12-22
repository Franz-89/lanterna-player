//! The one TIFF reader: the IFDs of an EXIF block, of a TIFF file and of a camera file that is a
//! TIFF. It reads through seeks, so a TIFF file is never loaded whole.

use std::io::{Read, Seek};

use super::io::{Budget, MAX_BLOCK};

/// Entries read from one IFD (a real one holds a few dozen).
const MAX_ENTRIES: usize = 512;
/// Longest value read for any tag but the XMP packet.
const MAX_VALUE: u64 = 4096;
/// Longest text kept.
const MAX_TEXT_CHARS: usize = 200;
/// Bytes of the TIFF header: byte order, number, offset of the first IFD.
const HEADER: u64 = 8;

const TAG_MAKE: u16 = 0x010F;
const TAG_MODEL: u16 = 0x0110;
const TAG_DATE_TIME: u16 = 0x0132;
const TAG_XMP: u16 = 0x02BC;
const TAG_EXIF_IFD: u16 = 0x8769;
const TAG_GPS_IFD: u16 = 0x8825;
const TAG_EXPOSURE: u16 = 0x829A;
const TAG_F_NUMBER: u16 = 0x829D;
const TAG_ISO: u16 = 0x8827;
const TAG_ISO_SPEED: u16 = 0x8833;
const TAG_EXPOSURE_INDEX: u16 = 0x8832;
const TAG_OFFSET_TIME: u16 = 0x9010;
const TAG_DATE_ORIGINAL: u16 = 0x9003;
const TAG_DATE_DIGITIZED: u16 = 0x9004;
const TAG_OFFSET_ORIGINAL: u16 = 0x9011;
const TAG_OFFSET_DIGITIZED: u16 = 0x9012;
const TAG_FOCAL: u16 = 0x920A;
const TAG_FOCAL_35: u16 = 0xA405;
const TAG_LENS: u16 = 0xA434;
const TAG_MAKER_NOTE: u16 = 0x927C;
/// Longest MakerNote read to look for an iPhone's identifier.
const MAX_MAKER_NOTE: u64 = 64 * 1024;
const TAG_GPS_LATITUDE: u16 = 2;
const TAG_GPS_LONGITUDE: u16 = 4;

/// The local date and time a picture was taken, as the camera wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Taken {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// The offset from UTC in minutes, when the file says one.
    pub offset_minutes: Option<i16>,
}

/// What the panel shows of the EXIF of a picture. A missing or unreadable value is `None`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Exif {
    pub make: Option<String>,
    pub model: Option<String>,
    pub lens: Option<String>,
    pub taken: Option<Taken>,
    /// Exposure time as numerator and denominator.
    pub exposure_secs: Option<(u32, u32)>,
    pub f_number: Option<f64>,
    pub iso: Option<u32>,
    pub focal_mm: Option<f64>,
    pub focal_35mm: Option<u32>,
    /// A latitude and a longitude are present. They are never read out.
    pub has_gps: bool,
}

impl Exif {
    /// Takes from `other` every value this one does not have.
    pub(super) fn fill_from(&mut self, other: Exif) {
        self.make = self.make.take().or(other.make);
        self.model = self.model.take().or(other.model);
        self.lens = self.lens.take().or(other.lens);
        self.taken = self.taken.or(other.taken);
        self.exposure_secs = self.exposure_secs.or(other.exposure_secs);
        self.f_number = self.f_number.or(other.f_number);
        self.iso = self.iso.or(other.iso);
        self.focal_mm = self.focal_mm.or(other.focal_mm);
        self.focal_35mm = self.focal_35mm.or(other.focal_35mm);
        self.has_gps |= other.has_gps;
    }
}

/// Which IFD the first one of a TIFF payload is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Root {
    /// The IFD0 of a file or of an EXIF block, with the EXIF and GPS IFDs it points to.
    Tiff,
    /// An IFD0 alone, whose pointers lead nowhere (a Canon CR3 keeps the others apart).
    Ifd0,
    Exif,
    Gps,
}

/// What one TIFF payload holds.
#[derive(Debug, Default)]
pub(super) struct Parsed {
    pub(super) exif: Exif,
    /// The XMP packet of tag 700.
    pub(super) xmp: Option<Vec<u8>>,
    /// The content identifier of an iPhone's MakerNote.
    pub(super) content_id: Option<String>,
    /// The headroom of the HDR gain map an iPhone's MakerNote gives.
    pub(super) apple_headroom: Option<f64>,
}

struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    field: [u8; 4],
}

#[derive(Default)]
struct Stamps {
    original: Option<String>,
    digitized: Option<String>,
    base: Option<String>,
    offset_original: Option<String>,
    offset_digitized: Option<String>,
    offset: Option<String>,
    /// Read from the EXIF IFD with the stamps, though they are no stamps.
    content_id: Option<String>,
    apple_headroom: Option<f64>,
}

struct Tiff<'a, R> {
    r: &'a mut R,
    budget: &'a mut Budget,
    start: u64,
    len: u64,
    big: bool,
}

/// Opens the TIFF payload that fills `len` bytes of `r` from `start`, and gives it with the offset
/// of its first IFD. `None` when it is not one.
fn open<'a, R: Read + Seek>(
    r: &'a mut R,
    budget: &'a mut Budget,
    start: u64,
    len: u64,
) -> Option<(Tiff<'a, R>, u64)> {
    let mut start = start;
    let mut len = len;
    if len >= 6 && budget.read_at(r, start, 6).as_deref() == Some(b"Exif\0\0") {
        start += 6;
        len -= 6;
    }
    if len < HEADER {
        return None;
    }
    let head = budget.read_at(r, start, HEADER)?;
    let big = match head.get(..2)? {
        b"II" => false,
        b"MM" => true,
        _ => return None,
    };
    let tiff = Tiff {
        r,
        budget,
        start,
        len,
        big,
    };
    // 42 is TIFF; the Olympus (`RO`, `RS`) and Panasonic (`U`) files keep the layout with their own
    // number, and a JPEG XR file with its own (0xBC01).
    if !matches!(
        tiff.u16_of(&head[2..]),
        42 | 0x4F52 | 0x5352 | 0x0055 | 0x01BC
    ) {
        return None;
    }
    let first = u64::from(tiff.u32_of(&head[4..]));
    Some((tiff, first))
}

/// Reads the TIFF payload that fills `len` bytes of `r` from `start`. `None` when it is not one.
pub(super) fn parse<R: Read + Seek>(
    r: &mut R,
    budget: &mut Budget,
    start: u64,
    len: u64,
    root: Root,
) -> Option<Parsed> {
    let (mut tiff, first) = open(r, budget, start, len)?;
    let mut out = Parsed::default();
    let mut stamps = Stamps::default();
    match root {
        Root::Tiff | Root::Ifd0 => {
            let entries = tiff.ifd(first)?;
            let (mut exif_ifd, mut gps_ifd) = (None, None);
            for e in &entries {
                match e.tag {
                    TAG_MAKE => out.exif.make = tiff.text(e),
                    TAG_MODEL => out.exif.model = tiff.text(e),
                    TAG_DATE_TIME => stamps.base = tiff.text(e),
                    TAG_XMP => out.xmp = tiff.value(e, MAX_BLOCK),
                    TAG_EXIF_IFD => exif_ifd = tiff.pointer(e),
                    TAG_GPS_IFD => gps_ifd = tiff.pointer(e),
                    _ => {}
                }
            }
            if root == Root::Tiff {
                // The pointers are followed once and never to IFD0 itself: no loop is possible.
                if let Some(off) = exif_ifd.filter(|o| *o != first) {
                    tiff.exif_ifd(off, &mut out.exif, &mut stamps);
                }
                if let Some(off) = gps_ifd.filter(|o| *o != first && Some(*o) != exif_ifd) {
                    tiff.gps_ifd(off, &mut out.exif);
                }
            }
        }
        Root::Exif => tiff.exif_ifd(first, &mut out.exif, &mut stamps),
        Root::Gps => tiff.gps_ifd(first, &mut out.exif),
    }
    out.exif.taken = stamps.taken();
    out.content_id = stamps.content_id.take();
    out.apple_headroom = stamps.apple_headroom;
    Some(out)
}

mod shooting;
pub(super) use shooting::build as shooting_block;

impl<R: Read + Seek> Tiff<'_, R> {
    fn u16_of(&self, b: &[u8]) -> u16 {
        let bytes = [b[0], b[1]];
        if self.big {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        }
    }

    fn u32_of(&self, b: &[u8]) -> u32 {
        let bytes = [b[0], b[1], b[2], b[3]];
        if self.big {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        }
    }

    fn bytes(&mut self, off: u64, n: u64) -> Option<Vec<u8>> {
        if off.checked_add(n)? > self.len {
            return None;
        }
        self.budget.read_at(self.r, self.start + off, n)
    }

    /// The entries of the IFD at `off`: as many as fit in the payload, at most [`MAX_ENTRIES`].
    fn ifd(&mut self, off: u64) -> Option<Vec<Entry>> {
        let head = self.bytes(off, 2)?;
        let fit = self.len.saturating_sub(off + 2) / 12;
        let n = usize::from(self.u16_of(&head))
            .min(MAX_ENTRIES)
            .min(usize::try_from(fit).ok()?);
        let raw = self.bytes(off + 2, n as u64 * 12)?;
        Some(
            raw.as_chunks::<12>()
                .0
                .iter()
                .map(|c| Entry {
                    tag: self.u16_of(c),
                    kind: self.u16_of(&c[2..]),
                    count: self.u32_of(&c[4..]),
                    field: [c[8], c[9], c[10], c[11]],
                })
                .collect(),
        )
    }

    /// The bytes of a value: in the entry when they fit in 4, else where it points. `None` when
    /// they pass `max` or the payload.
    fn value(&mut self, e: &Entry, max: u64) -> Option<Vec<u8>> {
        let size = type_size(e.kind)?.checked_mul(u64::from(e.count))?;
        if size == 0 || size > max {
            return None;
        }
        if size <= 4 {
            return Some(e.field[..size as usize].to_vec());
        }
        let off = u64::from(self.u32_of(&e.field));
        self.bytes(off, size)
    }

    fn text(&mut self, e: &Entry) -> Option<String> {
        if !matches!(e.kind, 1 | 2 | 7) {
            return None;
        }
        clean_text(&self.value(e, MAX_VALUE)?)
    }

    fn uint(&mut self, e: &Entry) -> Option<u32> {
        let v = self.value(e, MAX_VALUE)?;
        match e.kind {
            1 => v.first().map(|b| u32::from(*b)),
            3 if v.len() >= 2 => Some(u32::from(self.u16_of(&v))),
            4 if v.len() >= 4 => Some(self.u32_of(&v)),
            _ => None,
        }
    }

    fn pointer(&mut self, e: &Entry) -> Option<u64> {
        (matches!(e.kind, 4 | 13) && e.count == 1).then(|| u64::from(self.u32_of(&e.field)))
    }

    /// The first rational of an entry, `den` not zero.
    fn rational(&mut self, e: &Entry) -> Option<(u32, u32)> {
        if e.kind != 5 {
            return None;
        }
        let v = self.value(e, MAX_VALUE)?;
        let (num, den) = (self.u32_of(&v), self.u32_of(&v[4..]));
        (den != 0).then_some((num, den))
    }

    fn exif_ifd(&mut self, off: u64, out: &mut Exif, stamps: &mut Stamps) {
        let Some(entries) = self.ifd(off) else { return };
        let mut iso_fallback = None;
        for e in &entries {
            match e.tag {
                TAG_DATE_ORIGINAL => stamps.original = self.text(e),
                TAG_DATE_DIGITIZED => stamps.digitized = self.text(e),
                TAG_OFFSET_TIME => stamps.offset = self.text(e),
                TAG_OFFSET_ORIGINAL => stamps.offset_original = self.text(e),
                TAG_OFFSET_DIGITIZED => stamps.offset_digitized = self.text(e),
                TAG_EXPOSURE => {
                    out.exposure_secs = self.rational(e).filter(|(n, _)| *n > 0);
                }
                TAG_F_NUMBER => out.f_number = self.positive(e),
                TAG_FOCAL => out.focal_mm = self.positive(e),
                TAG_FOCAL_35 => out.focal_35mm = self.uint(e).filter(|v| *v > 0),
                TAG_LENS => out.lens = self.text(e),
                TAG_MAKER_NOTE => self.maker_note(e, stamps),
                TAG_ISO => out.iso = self.uint(e).filter(|v| *v > 0 && *v < 65_535),
                // The ISO tag holds 65535 when the real value is too large for it.
                TAG_ISO_SPEED | TAG_EXPOSURE_INDEX => {
                    iso_fallback = iso_fallback.or(self.uint(e).filter(|v| *v > 0));
                }
                _ => {}
            }
        }
        out.iso = out.iso.or(iso_fallback);
    }

    /// The identifier and the HDR headroom in the MakerNote of an iPhone; other makers' notes are
    /// not read further.
    fn maker_note(&mut self, e: &Entry, stamps: &mut Stamps) {
        let Some(note) = self.value(e, MAX_MAKER_NOTE) else {
            return;
        };
        stamps.content_id = super::apple::content_identifier(&note);
        stamps.apple_headroom = super::apple::hdr_headroom(&note);
    }

    fn positive(&mut self, e: &Entry) -> Option<f64> {
        let (n, d) = self.rational(e)?;
        let v = f64::from(n) / f64::from(d);
        (v.is_finite() && v > 0.0).then_some(v)
    }

    fn gps_ifd(&mut self, off: u64, out: &mut Exif) {
        let Some(entries) = self.ifd(off) else { return };
        let mut lat = None;
        let mut lon = None;
        for e in &entries {
            match e.tag {
                TAG_GPS_LATITUDE => lat = self.degrees(e),
                TAG_GPS_LONGITUDE => lon = self.degrees(e),
                _ => {}
            }
        }
        // A camera without a fix often writes zeros: that is no place.
        out.has_gps = matches!((lat, lon), (Some(a), Some(b)) if a != 0.0 || b != 0.0);
    }

    /// Degrees, minutes and seconds as one number, only to tell zero from a place.
    fn degrees(&mut self, e: &Entry) -> Option<f64> {
        if e.kind != 5 || e.count != 3 {
            return None;
        }
        let v = self.value(e, 24)?;
        let mut total = 0.0;
        for (i, part) in v.as_chunks::<8>().0.iter().enumerate() {
            let (n, d) = (self.u32_of(part), self.u32_of(&part[4..]));
            if d == 0 {
                return None;
            }
            total += f64::from(n) / f64::from(d) / 60f64.powi(i as i32);
        }
        total.is_finite().then_some(total)
    }
}

impl Stamps {
    /// DateTimeOriginal, else DateTimeDigitized, else DateTime: the first that is a real date.
    fn taken(&self) -> Option<Taken> {
        [
            (&self.original, &self.offset_original),
            (&self.digitized, &self.offset_digitized),
            (&self.base, &self.offset),
        ]
        .into_iter()
        .find_map(|(text, offset)| parse_taken(text.as_deref()?, offset.as_deref()))
    }
}

fn type_size(kind: u16) -> Option<u64> {
    Some(match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 => 8,
        _ => return None,
    })
}

/// Text up to the first NUL, without control characters, trimmed and cut to [`MAX_TEXT_CHARS`].
fn clean_text(raw: &[u8]) -> Option<String> {
    let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
    let text: String = String::from_utf8_lossy(&raw[..end])
        .chars()
        .filter(|c| !c.is_control() && *c != '\u{FFFD}')
        .collect();
    let text: String = text.trim().chars().take(MAX_TEXT_CHARS).collect();
    let text = text.trim_end().to_owned();
    (!text.is_empty()).then_some(text)
}

fn digits(s: &str) -> Option<u32> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// `YYYY:MM:DD HH:MM:SS` (EXIF's own form; `-` and `T` are accepted too), checked as a calendar
/// date and a time of day, with an optional `+HH:MM` offset.
fn parse_taken(text: &str, offset: Option<&str>) -> Option<Taken> {
    let t = text.trim();
    if !t.is_ascii() || t.len() < 19 {
        return None;
    }
    let sep = |i: usize, allowed: &[u8]| allowed.contains(&t.as_bytes()[i]);
    if !(sep(4, b":-") && sep(7, b":-") && sep(10, b" T") && sep(13, b":") && sep(16, b":")) {
        return None;
    }
    let year = digits(&t[0..4])?;
    let month = digits(&t[5..7])?;
    let day = digits(&t[8..10])?;
    let (hour, minute, second) = (
        digits(&t[11..13])?,
        digits(&t[14..16])?,
        digits(&t[17..19])?,
    );
    let valid = year >= 1
        && (1..=12).contains(&month)
        && (1..=days_in_month(year, month)).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60;
    valid.then(|| Taken {
        year: year as u16,
        month: month as u8,
        day: day as u8,
        hour: hour as u8,
        minute: minute as u8,
        second: second as u8,
        offset_minutes: offset.and_then(parse_offset),
    })
}

/// `+02:00` or `-05:30`, within the offsets that exist (-12:00 to +14:00).
fn parse_offset(text: &str) -> Option<i16> {
    let t = text.trim();
    if t.len() != 6 || !t.is_ascii() || &t[3..4] != ":" {
        return None;
    }
    let sign = match &t[0..1] {
        "+" => 1,
        "-" => -1,
        _ => return None,
    };
    let (h, m) = (digits(&t[1..3])?, digits(&t[4..6])?);
    let minutes = sign * (h * 60 + m) as i32;
    (m < 60 && (-12 * 60..=14 * 60).contains(&minutes)).then_some(minutes as i16)
}
