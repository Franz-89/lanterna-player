//! The header rewrite that turns a CUR into an ICO, in memory: the type becomes 1 and the hotspot
//! fields of each entry are zeroed. The ICO converter takes it from there.

use crate::error::{CoreError, Result};

const HEADER_BYTES: usize = 6;
const ENTRY_BYTES: usize = 16;
const MAX_ENTRIES: usize = 256;

pub(super) fn rewrite_cur_as_ico(bytes: &mut [u8]) -> Result<()> {
    if bytes.len() < HEADER_BYTES || bytes[0..4] != [0x00, 0x00, 0x02, 0x00] {
        return Err(CoreError::Io("invalid CUR header".into()));
    }
    let count = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
    if !(1..=MAX_ENTRIES).contains(&count) {
        return Err(CoreError::Io("invalid CUR entry count".into()));
    }
    let dir_end = HEADER_BYTES + count * ENTRY_BYTES;
    if bytes.len() < dir_end {
        return Err(CoreError::Io("truncated CUR directory".into()));
    }
    // Change resource type from CUR (2) to ICO (1).
    bytes[2] = 0x01;
    bytes[3] = 0x00;
    // Clear hotspot X/Y (planes and bit count in ICO) in every directory entry.
    for i in 0..count {
        let entry = HEADER_BYTES + i * ENTRY_BYTES;
        bytes[entry + 4..entry + 8].fill(0);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_type_and_zeroes_hotspots_for_all_entries() {
        let mut bytes = vec![0, 0, 2, 0, 2, 0];
        for hotspot in [[1u8, 0, 2, 0], [3, 0, 4, 0]] {
            bytes.extend_from_slice(&[16, 16, 0, 0]);
            bytes.extend_from_slice(&hotspot);
            bytes.extend_from_slice(&[0; 8]);
        }
        rewrite_cur_as_ico(&mut bytes).unwrap();
        assert_eq!(&bytes[0..4], &[0, 0, 1, 0]);
        for i in 0..2 {
            let entry = HEADER_BYTES + i * ENTRY_BYTES;
            assert_eq!(&bytes[entry + 4..entry + 8], &[0, 0, 0, 0]);
        }
    }

    #[test]
    fn rejects_invalid_or_truncated_cur() {
        assert!(rewrite_cur_as_ico(&mut [0, 0, 1, 0, 1, 0]).is_err());
        assert!(rewrite_cur_as_ico(&mut [0, 0, 2, 0, 0, 0]).is_err());
        assert!(rewrite_cur_as_ico(&mut [0, 0, 2, 0, 1, 0, 0, 0]).is_err());
    }
}
