//! CUR to ICO converter: changes the header type to 1 and zeroes each entry's hotspot fields.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::error::{CoreError, Result};

use super::{MAX_SOURCE_BYTES, check_file_size};

const HEADER_BYTES: usize = 6;
const ENTRY_BYTES: usize = 16;
const MAX_ENTRIES: usize = 256;

pub(super) fn convert(source: &Path, out: &Path) -> Result<()> {
    check_file_size(source, MAX_SOURCE_BYTES)?;
    let mut bytes = Vec::new();
    File::open(source)?
        .take(MAX_SOURCE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err(CoreError::Io("CUR file exceeds size limit".into()));
    }
    rewrite_cur_as_ico(&mut bytes)?;
    std::fs::write(out, &bytes)?;
    Ok(())
}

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
    use std::path::PathBuf;

    #[test]
    fn rewrites_type_and_zeroes_hotspots_for_all_entries() {
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/image/pointer.cur");
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("pointer.ico");
        convert(&fixture, &out).unwrap();

        let ico = std::fs::read(&out).unwrap();
        assert_eq!(&ico[0..4], &[0, 0, 1, 0]);
        let count = usize::from(u16::from_le_bytes([ico[4], ico[5]]));
        assert!(count >= 1);
        for i in 0..count {
            let entry = HEADER_BYTES + i * ENTRY_BYTES;
            assert_eq!(&ico[entry + 4..entry + 8], &[0, 0, 0, 0]);
        }
    }

    #[test]
    fn rejects_invalid_or_truncated_cur() {
        assert!(rewrite_cur_as_ico(&mut [0, 0, 1, 0, 1, 0]).is_err());
        assert!(rewrite_cur_as_ico(&mut [0, 0, 2, 0, 0, 0]).is_err());
        assert!(rewrite_cur_as_ico(&mut [0, 0, 2, 0, 1, 0, 0, 0]).is_err());
    }
}
