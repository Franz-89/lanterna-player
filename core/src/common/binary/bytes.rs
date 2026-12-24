//! Integers out of a byte slice at an offset, `None` when they do not fit.

/// Byte order of a TIFF structure or a binary format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Endian {
    Big,
    Little,
}

impl Endian {
    /// The byte order a TIFF structure starts with: `II` is little endian, `MM` big endian.
    pub(crate) fn of_tiff(b: &[u8]) -> Option<Endian> {
        match b.get(..2)? {
            b"II" => Some(Endian::Little),
            b"MM" => Some(Endian::Big),
            _ => None,
        }
    }

    /// `v` as the two bytes of a number in this byte order.
    pub(crate) fn u16_bytes(self, v: u16) -> [u8; 2] {
        match self {
            Endian::Big => v.to_be_bytes(),
            Endian::Little => v.to_le_bytes(),
        }
    }

    /// `v` as the four bytes of a number in this byte order.
    pub(crate) fn u32_bytes(self, v: u32) -> [u8; 4] {
        match self {
            Endian::Big => v.to_be_bytes(),
            Endian::Little => v.to_le_bytes(),
        }
    }

    pub(crate) fn u16(self, b: &[u8], at: usize) -> Option<u16> {
        let v = b.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(match self {
            Endian::Big => u16::from_be_bytes(v),
            Endian::Little => u16::from_le_bytes(v),
        })
    }

    pub(crate) fn u32(self, b: &[u8], at: usize) -> Option<u32> {
        let v = b.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(match self {
            Endian::Big => u32::from_be_bytes(v),
            Endian::Little => u32::from_le_bytes(v),
        })
    }

    pub(crate) fn u64(self, b: &[u8], at: usize) -> Option<u64> {
        let v = b.get(at..at.checked_add(8)?)?.try_into().ok()?;
        Some(match self {
            Endian::Big => u64::from_be_bytes(v),
            Endian::Little => u64::from_le_bytes(v),
        })
    }
}

pub(crate) fn be16(b: &[u8], at: usize) -> Option<u16> {
    Endian::Big.u16(b, at)
}

pub(crate) fn be32(b: &[u8], at: usize) -> Option<u32> {
    Endian::Big.u32(b, at)
}

pub(crate) fn be64(b: &[u8], at: usize) -> Option<u64> {
    Endian::Big.u64(b, at)
}

pub(crate) fn be_i32(b: &[u8], at: usize) -> Option<i32> {
    be32(b, at).map(|v| v as i32)
}

pub(crate) fn le32(b: &[u8], at: usize) -> Option<u32> {
    Endian::Little.u32(b, at)
}
