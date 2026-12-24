//! Bounded reading of the video timestamps at both ends of an `.MTS` clip.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Bytes read from the start of a clip.
const HEAD_BYTES: u64 = 128 * 1024;
/// Bytes read from the end of a clip.
const TAIL_BYTES: u64 = 512 * 1024;
const TS_PACKET: usize = 188;
/// A Blu-ray style source packet: a 4-byte arrival time before the transport packet.
const SOURCE_PACKET: usize = 192;

/// Smallest and largest video PTS (90 kHz) seen in the first and last bytes of a regular file, or
/// `None` when the file is not a recognisable transport stream or shows no video timestamps.
pub(super) fn video_pts_span(path: &Path) -> Option<(u64, u64)> {
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let head = read_range(&mut file, 0, HEAD_BYTES.min(len))?;
    let packet = packet_size(&head)?;
    let tail_start = len.saturating_sub(TAIL_BYTES) / packet as u64 * packet as u64;
    let tail = read_range(&mut file, tail_start, len - tail_start)?;
    let (first, _) = scan(&head, packet)?;
    let (_, last) = scan(&tail, packet)?;
    Some((first, last))
}

fn read_range(file: &mut File, start: u64, len: u64) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    file.take(len).read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn packet_size(buf: &[u8]) -> Option<usize> {
    let sync = |at: usize| buf.get(at) == Some(&0x47);
    if sync(SOURCE_PACKET + 4) && sync(4) && sync(2 * SOURCE_PACKET + 4) {
        Some(SOURCE_PACKET)
    } else if sync(0) && sync(TS_PACKET) && sync(2 * TS_PACKET) {
        Some(TS_PACKET)
    } else {
        None
    }
}

/// Minimum and maximum PTS of the video PES headers that start in `buf`.
fn scan(buf: &[u8], packet: usize) -> Option<(u64, u64)> {
    let skip = packet - TS_PACKET;
    let mut span: Option<(u64, u64)> = None;
    for chunk in buf.chunks_exact(packet) {
        let ts = &chunk[skip..];
        if ts[0] != 0x47 || ts[1] & 0x40 == 0 {
            continue;
        }
        let adaptation = (ts[3] >> 4) & 3;
        if adaptation & 1 == 0 {
            continue;
        }
        let payload_at = if adaptation & 2 != 0 {
            5 + usize::from(ts[4])
        } else {
            4
        };
        let Some(p) = ts.get(payload_at..).filter(|p| p.len() >= 14) else {
            continue;
        };
        if p[..3] != [0, 0, 1] || !(0xE0..=0xEF).contains(&p[3]) || p[7] & 0x80 == 0 {
            continue;
        }
        let pts = (u64::from(p[9] & 0x0E) << 29)
            | (u64::from(p[10]) << 22)
            | (u64::from(p[11] & 0xFE) << 14)
            | (u64::from(p[12]) << 7)
            | u64::from(p[13] >> 1);
        span = Some(span.map_or((pts, pts), |(lo, hi)| (lo.min(pts), hi.max(pts))));
    }
    span
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// One 192-byte source packet starting a video PES with `pts`.
    pub(in crate::media::avchd) fn video_packet(pts: u64) -> Vec<u8> {
        let mut p = vec![0u8; SOURCE_PACKET];
        p[4] = 0x47;
        p[5] = 0x40;
        p[6] = 0x11;
        p[7] = 0x10;
        p[8..12].copy_from_slice(&[0, 0, 1, 0xE0]);
        p[14] = 0x80;
        p[15] = 0x80;
        p[16] = 5;
        p[17] = 0x21 | ((pts >> 29) & 0x0E) as u8;
        p[18] = (pts >> 22) as u8;
        p[19] = 0x01 | ((pts >> 14) & 0xFE) as u8;
        p[20] = (pts >> 7) as u8;
        p[21] = 0x01 | ((pts << 1) & 0xFE) as u8;
        p
    }

    #[test]
    fn reads_the_first_and_last_video_timestamps_of_source_packets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("00000.MTS");
        let mut bytes = Vec::new();
        for pts in [126_000_u64, 129_600, 4_000_000, 4_003_600] {
            bytes.extend(video_packet(pts));
        }
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(video_pts_span(&path), Some((126_000, 4_003_600)));
    }

    #[test]
    fn unreadable_or_foreign_data_has_no_span() {
        let dir = tempfile::tempdir().unwrap();
        let junk = dir.path().join("junk.MTS");
        std::fs::write(&junk, vec![7u8; 5000]).unwrap();
        assert_eq!(video_pts_span(&junk), None);
        assert_eq!(video_pts_span(&dir.path().join("missing.MTS")), None);
        assert_eq!(video_pts_span(dir.path()), None);
    }
}
