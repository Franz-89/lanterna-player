//! The framing of Setup's payload, shared by the release packer (`payload.rs`) and the build script that writes
//! the test fixture: the magic, the manifest length (4 bytes, little endian) and the manifest itself. The XZ
//! compressed file bodies follow. Dependency-free apart from `std`, so the build script can include this file.

use std::io::{self, Write};

/// Identifies a payload and its framing version.
pub const MAGIC: &[u8; 8] = b"LNTPAY01";

/// Writes the magic, the length of `manifest` and `manifest`.
pub fn write_payload_header(out: &mut impl Write, manifest: &[u8]) -> io::Result<()> {
    out.write_all(MAGIC)?;
    out.write_all(&u32::try_from(manifest.len()).unwrap().to_le_bytes())?;
    out.write_all(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_is_magic_then_little_endian_length_then_manifest() {
        let mut out = Vec::new();
        write_payload_header(&mut out, b"{\"a\":1}").unwrap();
        assert_eq!(&out[..8], b"LNTPAY01");
        assert_eq!(&out[8..12], &[7, 0, 0, 0]);
        assert_eq!(&out[12..], b"{\"a\":1}");
    }
}
