//! Helpers shared by the unit tests of the camera-format parsers: synthetic MP4 boxes, protobuf
//! varints and the folder of real camera recordings.

use std::path::{Path, PathBuf};

/// An MP4 box: 32-bit size, four-character type, payload.
pub(crate) fn mp4_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut v = ((8 + payload.len()) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(kind);
    v.extend_from_slice(payload);
    v
}

/// An MP4 "full box": a box whose payload starts with a zero version and flags word.
pub(crate) fn mp4_full_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    mp4_box(kind, &[&[0u8; 4][..], payload].concat())
}

/// Appends `v` as a protobuf base-128 varint.
pub(crate) fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v & 0x7f) as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// The folder of real camera recordings: `LANTERNA_CAMPIONI`, else the author's Windows folder.
pub(crate) fn camera_sample_root() -> PathBuf {
    std::env::var_os("LANTERNA_CAMPIONI")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\WebDev\campioni-360"))
}

/// A real recording under [`camera_sample_root`], or `None` (after printing why) so the test skips itself.
pub(crate) fn existing_camera_sample(relative: impl AsRef<Path>) -> Option<PathBuf> {
    let p = camera_sample_root().join(relative);
    if !p.is_file() {
        println!("SKIPPED: {} not found", p.display());
        return None;
    }
    Some(p)
}

/// The start of a JPEG file: an optional XMP segment, a frame header of `size` and a scan.
pub(crate) fn jpeg(size: (u16, u16), xmp: Option<&str>) -> Vec<u8> {
    let mut b = vec![0xFF, 0xD8];
    if let Some(xmp) = xmp {
        let payload = [&b"http://ns.adobe.com/xap/1.0/\0"[..], xmp.as_bytes()].concat();
        b.extend_from_slice(&[0xFF, 0xE1]);
        b.extend_from_slice(&(payload.len() as u16 + 2).to_be_bytes());
        b.extend_from_slice(&payload);
    }
    // SOF0: length 11, 8 bits, height, width, one component.
    b.extend_from_slice(&[0xFF, 0xC0, 0, 11, 8]);
    b.extend_from_slice(&size.1.to_be_bytes());
    b.extend_from_slice(&size.0.to_be_bytes());
    b.extend_from_slice(&[1, 1, 0x11, 0]);
    b.extend_from_slice(&[0xFF, 0xDA, 0, 4, 0, 0, 0x12, 0x34, 0xFF, 0xD9]);
    b
}

pub(crate) fn write_test_file(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}
