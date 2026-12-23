//! The index of pictures of a JPEG file (Multi-Picture Format, CIPA DC-007): where the pictures
//! after the first lie in the file.

use crate::common::binary::bytes::Endian;

const NAME: &[u8] = b"MPF\0";
const TAG_ENTRIES: u16 = 0xB002;
/// Bytes of one picture's entry: its attributes, size, offset, and two dependent pictures.
const ENTRY_LEN: usize = 16;
/// Most pictures read from an index: a phone's holds two to four.
const MAX_IMAGES: usize = 16;
/// Most entries of the index's first IFD read.
const MAX_TAGS: usize = 64;

struct Tiff<'a> {
    bytes: &'a [u8],
    order: Endian,
}

impl Tiff<'_> {
    fn u16_at(&self, at: usize) -> Option<u16> {
        self.order.u16(self.bytes, at)
    }

    fn u32_at(&self, at: usize) -> Option<u32> {
        self.order.u32(self.bytes, at)
    }
}

/// `(start, len)` in the file of the pictures after the first one, from the APP2 segment `payload`
/// (`MPF\0` and the TIFF structure after it) that starts at byte `payload_at` of the file.
/// Offsets in the index count from the TIFF header, which is where the name ends. Pictures that
/// start before it or have no size are left out.
pub(super) fn pictures(payload: &[u8], payload_at: u64) -> Vec<(u64, u64)> {
    typed(payload, payload_at)
        .into_iter()
        .map(|(start, len, _)| (start, len))
        .collect()
}

/// The two kinds of "large thumbnail" of an index: a smaller copy of the first picture.
pub(super) fn is_preview(kind: u32) -> bool {
    matches!(kind, 0x01_0001 | 0x01_0002)
}

/// Like [`pictures`], with the type code of each picture as `(start, len, type)`.
pub(super) fn typed(payload: &[u8], payload_at: u64) -> Vec<(u64, u64, u32)> {
    read(payload, payload_at).unwrap_or_default()
}

fn read(payload: &[u8], payload_at: u64) -> Option<Vec<(u64, u64, u32)>> {
    let tiff_bytes = payload.strip_prefix(NAME)?;
    let tiff = Tiff {
        bytes: tiff_bytes,
        order: Endian::of_tiff(tiff_bytes)?,
    };
    if tiff.u16_at(2)? != 42 {
        return None;
    }
    let ifd = usize::try_from(tiff.u32_at(4)?).ok()?;
    let tags = usize::from(tiff.u16_at(ifd)?).min(MAX_TAGS);
    let tiff_at = payload_at + NAME.len() as u64;
    for i in 0..tags {
        let entry = ifd + 2 + i * 12;
        if tiff.u16_at(entry)? != TAG_ENTRIES {
            continue;
        }
        let count = usize::try_from(tiff.u32_at(entry + 4)?).ok()? / ENTRY_LEN;
        let at = usize::try_from(tiff.u32_at(entry + 8)?).ok()?;
        return (1..count.min(MAX_IMAGES))
            .map(|n| {
                let one = at + n * ENTRY_LEN;
                let kind = tiff.u32_at(one)? & 0x00FF_FFFF;
                let len = u64::from(tiff.u32_at(one + 4)?);
                let offset = u64::from(tiff.u32_at(one + 8)?);
                Some((offset != 0 && len != 0).then(|| (tiff_at + offset, len, kind)))
            })
            .collect::<Option<Vec<_>>>()
            .map(|all| all.into_iter().flatten().collect());
    }
    None
}
