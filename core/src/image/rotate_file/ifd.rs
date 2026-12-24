//! The first directory of a TIFF structure: an EXIF block of a JPEG or a HEIC, or a TIFF file.

use super::SaveError;
use crate::common::binary::bytes::Endian;

const TAG_ORIENTATION: u16 = 0x0112;
const TIFF_SHORT: u16 = 3;

/// IFD0 of a block that starts with a TIFF header.
pub(super) struct Ifd0 {
    pub(super) order: Endian,
    /// Where the entries start, in the block.
    entries_at: usize,
    pub(super) count: usize,
    /// The entry of the Orientation tag, if there is one (a directory holding two is refused).
    pub(super) orientation: Option<usize>,
}

impl Ifd0 {
    pub(super) fn read(tiff: &[u8]) -> Result<Self, SaveError> {
        const BAD: SaveError = SaveError::Refused("the EXIF block does not parse");
        let order = Endian::of_tiff(tiff).ok_or(BAD)?;
        if order.u16(tiff, 2) != Some(42) {
            return Err(BAD);
        }
        let ifd0 = order.u32(tiff, 4).ok_or(BAD)?;
        let ifd0 = usize::try_from(ifd0).map_err(|_| BAD)?;
        let count = usize::from(order.u16(tiff, ifd0).ok_or(BAD)?);
        let entries_at = ifd0 + 2;
        // The entries and the offset of the next directory must be inside the block.
        if entries_at + count * 12 + 4 > tiff.len() {
            return Err(BAD);
        }
        let mut ifd = Self {
            order,
            entries_at,
            count,
            orientation: None,
        };
        for k in 0..count {
            let entry = entries_at + k * 12;
            if ifd.tag(tiff, k) == Some(TAG_ORIENTATION) && ifd.orientation.replace(entry).is_some()
            {
                return Err(SaveError::Refused("two Orientation tags"));
            }
        }
        Ok(ifd)
    }

    /// The orientation the directory gives the picture: 1 without a tag or with one out of range.
    pub(super) fn shown(&self, tiff: &[u8]) -> u8 {
        self.orientation
            .and_then(|entry| self.order.u16(tiff, entry + 8))
            .filter(|v| (1..=8).contains(v))
            .map_or(1, |v| v as u8)
    }

    /// Whether the entry at `entry` holds one SHORT.
    pub(super) fn is_one_short(&self, tiff: &[u8], entry: usize) -> bool {
        self.order.u16(tiff, entry + 2) == Some(TIFF_SHORT)
            && self.order.u32(tiff, entry + 4) == Some(1)
    }

    fn tag(&self, tiff: &[u8], k: usize) -> Option<u16> {
        self.order.u16(tiff, self.entries_at + k * 12)
    }

    /// The first entry whose tag comes after the Orientation one, or the count of entries.
    pub(super) fn first_after_orientation(&self, tiff: &[u8]) -> usize {
        (0..self.count)
            .find(|k| self.tag(tiff, *k) > Some(TAG_ORIENTATION))
            .unwrap_or(self.count)
    }

    /// Whether the entries before `at` all have smaller tags than the Orientation one, and those
    /// from it on greater ones.
    pub(super) fn is_split_at(&self, tiff: &[u8], at: usize) -> bool {
        (0..self.count).all(|k| (self.tag(tiff, k) < Some(TAG_ORIENTATION)) == (k < at))
    }

    /// A directory with the entries of this one and the Orientation before entry `before`, with the
    /// same next directory.
    pub(super) fn with_orientation(
        &self,
        tiff: &[u8],
        before: usize,
        new: u8,
    ) -> Result<Vec<u8>, SaveError> {
        let count = u16::try_from(self.count + 1)
            .map_err(|_| SaveError::Refused("the directory is full"))?;
        let end = self.entries_at + self.count * 12;
        let entries = &tiff[self.entries_at..end];
        let order = self.order;
        let mut block = order.u16_bytes(count).to_vec();
        block.extend_from_slice(&entries[..before * 12]);
        block.extend_from_slice(&order.u16_bytes(TAG_ORIENTATION));
        block.extend_from_slice(&order.u16_bytes(TIFF_SHORT));
        block.extend_from_slice(&order.u32_bytes(1));
        block.extend_from_slice(&order.u16_bytes(u16::from(new)));
        block.extend_from_slice(&[0, 0]);
        block.extend_from_slice(&entries[before * 12..]);
        block.extend_from_slice(&tiff[end..end + 4]);
        Ok(block)
    }
}
