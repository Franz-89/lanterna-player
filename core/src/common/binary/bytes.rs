//! Integers out of a byte slice at an offset, `None` when they do not fit.

/// Byte order of a TIFF structure or a binary format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Endian {
    Big,
    Little,
}

impl Endian {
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

pub(crate) fn le16(b: &[u8], at: usize) -> Option<u16> {
    Endian::Little.u16(b, at)
}

pub(crate) fn le32(b: &[u8], at: usize) -> Option<u32> {
    Endian::Little.u32(b, at)
}
