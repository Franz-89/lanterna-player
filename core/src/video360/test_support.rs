//! Helpers shared by the unit tests of the camera-format parsers: synthetic MP4 boxes, protobuf
//! varints and the folder of real camera recordings.

use std::path::PathBuf;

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
pub(crate) fn existing_camera_sample(relative: &str) -> Option<PathBuf> {
    let p = camera_sample_root().join(relative);
    if !p.is_file() {
        println!("SKIPPED: {} not found", p.display());
        return None;
    }
    Some(p)
}
