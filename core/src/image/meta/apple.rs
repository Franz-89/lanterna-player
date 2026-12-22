//! What an iPhone writes in the MakerNote of a photo: the identifier that names the clip of its
//! Live Photo, and the two numbers its HDR gain map is scaled by.

/// The tag of the content identifier in Apple's MakerNote.
const TAG_CONTENT_IDENTIFIER: u16 = 0x0011;
/// The two tags Apple's documented formula for the headroom of the gain map reads.
const TAG_HDR_A: u16 = 0x0021;
const TAG_HDR_B: u16 = 0x0030;
/// Where the MakerNote starts: the name of the maker, a NUL, a version and the byte order.
const HEADER: &str = "Apple iOS\0";
/// Bytes before the byte order mark, and before the first entry.
const ORDER_AT: usize = HEADER.len() + 2;
const IFD_AT: usize = ORDER_AT + 2;
/// Entries read: a real MakerNote holds a few dozen.
const MAX_ENTRIES: usize = 256;
/// Longest identifier kept (a UUID is 36).
const MAX_ID: usize = 128;
/// Tag types: ASCII text, unsigned and signed rationals.
const KIND_TEXT: u16 = 2;
const KIND_RATIONAL: u16 = 5;
const KIND_SIGNED_RATIONAL: u16 = 10;

/// Whether `note` is the MakerNote of an iPhone.
pub(super) fn is_apple(note: &[u8]) -> bool {
    note.starts_with(HEADER.as_bytes())
}

/// An entry of the IFD of the note.
struct Entry {
    tag: u16,
    kind: u16,
    size: u32,
    field: usize,
}

/// The IFD behind the header; offsets in it count from the start of the note.
struct Note<'a> {
    bytes: &'a [u8],
    big: bool,
}

impl<'a> Note<'a> {
    fn new(bytes: &'a [u8]) -> Option<Self> {
        if !is_apple(bytes) {
            return None;
        }
        let big = match bytes.get(ORDER_AT..IFD_AT)? {
            b"MM" => true,
            b"II" => false,
            _ => return None,
        };
        Some(Self { bytes, big })
    }

    fn u16_at(&self, at: usize) -> Option<u16> {
        let b: [u8; 2] = self.bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    }

    fn u32_at(&self, at: usize) -> Option<u32> {
        let b: [u8; 4] = self.bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        })
    }

    fn entries(&self) -> impl Iterator<Item = Entry> + '_ {
        let count = self
            .u16_at(IFD_AT)
            .map_or(0, |n| usize::from(n).min(MAX_ENTRIES));
        (0..count).filter_map(move |i| {
            let at = IFD_AT + 2 + i * 12;
            Some(Entry {
                tag: self.u16_at(at)?,
                kind: self.u16_at(at + 2)?,
                size: self.u32_at(at + 4)?,
                field: at + 8,
            })
        })
    }

    /// The bytes of the value of `e`: in the entry itself when they fit, else where it points.
    fn value(&self, e: &Entry, len: usize) -> Option<&'a [u8]> {
        if len <= 4 {
            self.bytes.get(e.field..e.field + len)
        } else {
            let at = usize::try_from(self.u32_at(e.field)?).ok()?;
            self.bytes.get(at..at.checked_add(len)?)
        }
    }

    /// The value of a tag that holds one rational number.
    fn rational(&self, tag: u16) -> Option<f64> {
        let e = self.entries().find(|e| e.tag == tag)?;
        if !matches!(e.kind, KIND_RATIONAL | KIND_SIGNED_RATIONAL) || e.size != 1 {
            return None;
        }
        let at = usize::try_from(self.u32_at(e.field)?).ok()?;
        let (n, d) = (self.u32_at(at)?, self.u32_at(at + 4)?);
        if d == 0 {
            return None;
        }
        let n = if e.kind == KIND_SIGNED_RATIONAL {
            f64::from(n as i32)
        } else {
            f64::from(n)
        };
        let v = n / f64::from(d);
        v.is_finite().then_some(v)
    }
}

/// The content identifier in the MakerNote `note`: an IFD behind the header whose offsets count
/// from the start of the note. `None` when there is none, or the note is damaged.
pub(super) fn content_identifier(note: &[u8]) -> Option<String> {
    let note = Note::new(note)?;
    note.entries().find_map(|e| {
        if e.tag != TAG_CONTENT_IDENTIFIER || e.kind != KIND_TEXT {
            return None;
        }
        let value = note.value(&e, usize::try_from(e.size).ok()?)?;
        let text = value.split(|b| *b == 0).next()?;
        let text = std::str::from_utf8(text).ok()?.trim();
        (!text.is_empty() && text.len() <= MAX_ID).then(|| text.to_owned())
    })
}

/// How many times brighter than the plain picture the gain map lets a pixel become, from Apple's
/// own formula over the two tags it keeps for it (at least 1). `None` when the note has no such
/// tags or the numbers make no sense.
pub(super) fn hdr_headroom(note: &[u8]) -> Option<f64> {
    let note = Note::new(note)?;
    let (a, b) = (note.rational(TAG_HDR_A)?, note.rational(TAG_HDR_B)?);
    let stops = match (a < 1.0, b <= 0.01) {
        (true, true) => -20.0 * b + 1.8,
        (true, false) => -0.101 * b + 1.601,
        (false, true) => -70.0 * b + 3.0,
        (false, false) => -0.303 * b + 2.303,
    };
    let headroom = stops.max(0.0).exp2();
    (headroom.is_finite() && headroom <= 64.0).then_some(headroom)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A MakerNote with the two HDR tags as signed rationals over 1000 (a `None` leaves the tag out).
    fn note(a: Option<i32>, b: Option<i32>) -> Vec<u8> {
        let tags: Vec<(u16, i32)> = [(TAG_HDR_A, a), (TAG_HDR_B, b)]
            .into_iter()
            .filter_map(|(tag, v)| Some((tag, v?)))
            .collect();
        let mut note = b"Apple iOS\0\0\x01MM".to_vec();
        note.extend_from_slice(&(tags.len() as u16).to_be_bytes());
        let values_at = IFD_AT + 2 + tags.len() * 12 + 4;
        for (i, (tag, _)) in tags.iter().enumerate() {
            note.extend_from_slice(&tag.to_be_bytes());
            note.extend_from_slice(&KIND_SIGNED_RATIONAL.to_be_bytes());
            note.extend_from_slice(&1u32.to_be_bytes());
            note.extend_from_slice(&((values_at + i * 8) as u32).to_be_bytes());
        }
        note.extend_from_slice(&[0; 4]);
        for (_, v) in &tags {
            note.extend_from_slice(&v.to_be_bytes());
            note.extend_from_slice(&1000u32.to_be_bytes());
        }
        note
    }

    fn headroom(a: i32, b: i32) -> f64 {
        hdr_headroom(&note(Some(a), Some(b))).unwrap()
    }

    #[test]
    fn the_headroom_follows_apples_formula_in_each_of_its_four_cases() {
        let close = |v: f64, stops: f64| assert!((v - stops.exp2()).abs() < 1e-9, "{v}");
        close(headroom(500, 5), -20.0 * 0.005 + 1.8);
        close(headroom(500, 500), -0.101 * 0.5 + 1.601);
        close(headroom(2000, 5), -70.0 * 0.005 + 3.0);
        close(headroom(1500, 500), -0.303 * 0.5 + 2.303);
    }

    #[test]
    fn a_note_without_the_tags_or_with_numbers_that_make_no_sense_gives_no_headroom() {
        assert!(hdr_headroom(&note(Some(1500), None)).is_none());
        assert!(hdr_headroom(&note(None, None)).is_none());
        assert!(hdr_headroom(b"Apple iOS\0").is_none());
        assert!(hdr_headroom(b"Canon").is_none());
        // Far past the 6 stops a phone reaches.
        assert!(hdr_headroom(&note(Some(2000), Some(-100_000))).is_none());
        // Less light than the plain picture counts as none.
        assert_eq!(headroom(1500, 100_000), 1.0);
        let mut zero_denominator = note(Some(1500), Some(500));
        let at = zero_denominator.len() - 4;
        zero_denominator[at..].copy_from_slice(&0u32.to_be_bytes());
        assert!(hdr_headroom(&zero_denominator).is_none());
    }
}
