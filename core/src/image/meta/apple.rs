//! The identifier an iPhone writes in the MakerNote of a photo, which names the clip of its Live
//! Photo.

/// The tag of the content identifier in Apple's MakerNote.
const TAG_CONTENT_IDENTIFIER: u16 = 0x0011;
/// Where the MakerNote starts: the name of the maker, a NUL, a version and the byte order.
const HEADER: &str = "Apple iOS\0";
/// Bytes before the byte order mark, and before the first entry.
const ORDER_AT: usize = HEADER.len() + 2;
const IFD_AT: usize = ORDER_AT + 2;
/// Entries read: a real MakerNote holds a few dozen.
const MAX_ENTRIES: usize = 256;
/// Longest identifier kept (a UUID is 36).
const MAX_ID: usize = 128;

/// Whether `note` is the MakerNote of an iPhone.
pub(super) fn is_apple(note: &[u8]) -> bool {
    note.starts_with(HEADER.as_bytes())
}

/// The content identifier in the MakerNote `note`: an IFD behind the header whose offsets count
/// from the start of the note. `None` when there is none, or the note is damaged.
pub(super) fn content_identifier(note: &[u8]) -> Option<String> {
    if !is_apple(note) {
        return None;
    }
    let big = match note.get(ORDER_AT..IFD_AT)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let u16_at = |at: usize| {
        let b: [u8; 2] = note.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    };
    let u32_at = |at: usize| {
        let b: [u8; 4] = note.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        })
    };
    let count = usize::from(u16_at(IFD_AT)?).min(MAX_ENTRIES);
    (0..count).find_map(|i| {
        let entry = IFD_AT + 2 + i * 12;
        if u16_at(entry)? != TAG_CONTENT_IDENTIFIER || u16_at(entry + 2)? != 2 {
            return None;
        }
        let size = usize::try_from(u32_at(entry + 4)?).ok()?;
        let value = if size <= 4 {
            note.get(entry + 8..entry + 8 + size)?
        } else {
            let at = usize::try_from(u32_at(entry + 8)?).ok()?;
            note.get(at..at.checked_add(size)?)?
        };
        let text = value.split(|b| *b == 0).next()?;
        let text = std::str::from_utf8(text).ok()?.trim();
        (!text.is_empty() && text.len() <= MAX_ID).then(|| text.to_owned())
    })
}
