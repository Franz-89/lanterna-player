use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::time::Duration;

use super::super::device::DeviceProfile;
use super::super::media::{
    AudioCodec, AudioStream, CastMedia, Container, Hdr, SubCodec, SubtitleStream, VideoCodec,
    VideoStream,
};
use super::super::plan::{CastMode, CastPrefs, EncoderCaps, HwSupport, Quality, decide};
use super::*;

fn bx(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = ((8 + payload.len()) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    out
}

fn full_bx(kind: &[u8; 4], version: u8, flags: [u8; 3], payload: &[u8]) -> Vec<u8> {
    let mut p = vec![version, flags[0], flags[1], flags[2]];
    p.extend_from_slice(payload);
    bx(kind, &p)
}

fn mvhd_v0(timescale: u32, duration: u32) -> Vec<u8> {
    let mut p = vec![0u8; 96];
    p[8..12].copy_from_slice(&timescale.to_be_bytes());
    p[12..16].copy_from_slice(&duration.to_be_bytes());
    full_bx(b"mvhd", 0, [0; 3], &p)
}

fn tkhd_v0(enabled: bool, track_id: u32, duration: u32) -> Vec<u8> {
    let mut p = vec![0u8; 80];
    p[8..12].copy_from_slice(&track_id.to_be_bytes());
    p[16..20].copy_from_slice(&duration.to_be_bytes());
    full_bx(b"tkhd", 0, [0, 0, u8::from(enabled)], &p)
}

fn mdhd_v0(timescale: u32, duration: u32) -> Vec<u8> {
    let mut p = vec![0u8; 20];
    p[8..12].copy_from_slice(&timescale.to_be_bytes());
    p[12..16].copy_from_slice(&duration.to_be_bytes());
    full_bx(b"mdhd", 0, [0; 3], &p)
}

fn hdlr(kind: &[u8; 4]) -> Vec<u8> {
    let mut p = vec![0u8; 20];
    p[4..8].copy_from_slice(kind);
    full_bx(b"hdlr", 0, [0; 3], &p)
}

fn stsd_entry(codec: &[u8; 4]) -> Vec<u8> {
    let entry = bx(codec, &[0u8; 78]);
    let mut p = 1u32.to_be_bytes().to_vec();
    p.extend(entry);
    full_bx(b"stsd", 0, [0; 3], &p)
}

fn stts_box(entries: &[(u32, u32)]) -> Vec<u8> {
    let mut p = (entries.len() as u32).to_be_bytes().to_vec();
    for &(c, d) in entries {
        p.extend_from_slice(&c.to_be_bytes());
        p.extend_from_slice(&d.to_be_bytes());
    }
    full_bx(b"stts", 0, [0; 3], &p)
}

fn ctts_box(version: u8, entries: &[(u32, i32)]) -> Vec<u8> {
    let mut p = (entries.len() as u32).to_be_bytes().to_vec();
    for &(c, o) in entries {
        p.extend_from_slice(&c.to_be_bytes());
        p.extend_from_slice(&o.to_be_bytes());
    }
    full_bx(b"ctts", version, [0; 3], &p)
}

fn stss_box(samples_1_based: &[u32]) -> Vec<u8> {
    let mut p = (samples_1_based.len() as u32).to_be_bytes().to_vec();
    for &s in samples_1_based {
        p.extend_from_slice(&s.to_be_bytes());
    }
    full_bx(b"stss", 0, [0; 3], &p)
}

fn stsz_box(sample_count: u32) -> Vec<u8> {
    let mut p = 100u32.to_be_bytes().to_vec();
    p.extend_from_slice(&sample_count.to_be_bytes());
    full_bx(b"stsz", 0, [0; 3], &p)
}

fn elst_v0(entries: &[(u32, i32, i16)]) -> Vec<u8> {
    let mut p = (entries.len() as u32).to_be_bytes().to_vec();
    for &(dur, media_time, rate) in entries {
        p.extend_from_slice(&dur.to_be_bytes());
        p.extend_from_slice(&media_time.to_be_bytes());
        p.extend_from_slice(&rate.to_be_bytes());
        p.extend_from_slice(&0u16.to_be_bytes());
    }
    full_bx(b"elst", 0, [0; 3], &p)
}

fn build_mp4(moov_children: &[u8]) -> Vec<u8> {
    let ftyp = bx(b"ftyp", b"isom\0\0\0\0isom");
    let mdat = bx(b"mdat", &[0u8; 32]);
    let moov = bx(b"moov", moov_children);
    [ftyp, mdat, moov].concat()
}

fn ebml_vint_id(id: u32) -> Vec<u8> {
    let bytes = id.to_be_bytes();
    let first = bytes.iter().position(|&b| b != 0).unwrap_or(3);
    bytes[first..].to_vec()
}

fn ebml_vint_size(size: u64) -> Vec<u8> {
    for len in 1..=8 {
        let max_val = (1u64 << (7 * len)) - 2;
        if size <= max_val {
            let mut out = vec![0u8; len];
            let mut v = size;
            for b in out.iter_mut().rev() {
                *b = (v & 0xFF) as u8;
                v >>= 8;
            }
            out[0] |= 1u8 << (8 - len);
            return out;
        }
    }
    unreachable!()
}

fn mkv_el(id: u32, body: &[u8]) -> Vec<u8> {
    let mut out = ebml_vint_id(id);
    out.extend(ebml_vint_size(body.len() as u64));
    out.extend_from_slice(body);
    out
}

fn mkv_uint(id: u32, val: u64) -> Vec<u8> {
    let bytes = val.to_be_bytes();
    let first = bytes.iter().position(|&b| b != 0).unwrap_or(7);
    mkv_el(id, &bytes[first..])
}

#[test]
fn mp4_stss_with_stts_ctts_and_edit_list_gives_presentation_times() {
    // 24000/1001 fps: 6 samples, keyframes at 1 and 4 (1-based).
    // Sample 0: dts=0, cts=+2002 -> raw_pts=2002
    // Sample 3: dts=3003, cts=+2002 -> raw_pts=5005
    // Edit list: empty 1000ms (movie_ts=1000 -> 1.000s), then media_time=2002 for 6006ms.
    let stbl = bx(
        b"stbl",
        &[
            stsd_entry(b"avc1"),
            stts_box(&[(6, 1001)]),
            ctts_box(1, &[(4, 2002), (2, -1001)]),
            stss_box(&[1, 4]),
            stsz_box(6),
        ]
        .concat(),
    );
    let mdia = bx(
        b"mdia",
        &[mdhd_v0(24000, 6006), hdlr(b"vide"), bx(b"minf", &stbl)].concat(),
    );
    let edts = bx(b"edts", &elst_v0(&[(1000, -1, 1), (250, 2002, 1)]));
    let trak = bx(b"trak", &[tkhd_v0(true, 1, 1250), edts, mdia].concat());
    let data = build_mp4(&[mvhd_v0(1000, 1250), trak].concat());

    let idx = read_keyframes_reader(&mut Cursor::new(&data), data.len() as u64).unwrap();
    assert_eq!(idx.duration, Some(Duration::from_millis(1250)));
    assert_eq!(
        idx.keyframes,
        vec![
            Duration::from_millis(1000),
            Duration::from_nanos(1_000_000_000 + 125_125_000),
        ]
    );
}

#[test]
fn mp4_trimmed_edit_list_aligns_mid_frame_to_first_kept_sample() {
    // Sample 0 at 0 (keyframe, discarded), sample 1 at 640 (frame), sample 2 at 1280 (keyframe).
    // media_time = 500 falls between sample 0 and sample 1 -> first kept sample is 1 (640),
    // so keyframe 2 sits at (1280 - 640) = 640 ticks.
    let stbl = bx(
        b"stbl",
        &[
            stsd_entry(b"avc1"),
            stts_box(&[(3, 640)]),
            stss_box(&[1, 3]),
            stsz_box(3),
        ]
        .concat(),
    );
    let mdia = bx(
        b"mdia",
        &[mdhd_v0(19200, 1920), hdlr(b"vide"), bx(b"minf", &stbl)].concat(),
    );
    let edts = bx(b"edts", &elst_v0(&[(1000, 500, 1)]));
    let trak = bx(b"trak", &[tkhd_v0(true, 1, 1000), edts, mdia].concat());
    let data = build_mp4(&[mvhd_v0(1000, 1000), trak].concat());

    let idx = read_keyframes_reader(&mut Cursor::new(&data), data.len() as u64).unwrap();
    assert_eq!(idx.keyframes, vec![Duration::from_nanos(33_333_333)]);
}

#[test]
fn mp4_without_stss_treats_every_sample_as_keyframe() {
    let stbl = bx(
        b"stbl",
        &[stsd_entry(b"mjpg"), stts_box(&[(5, 100)]), stsz_box(5)].concat(),
    );
    let mdia = bx(
        b"mdia",
        &[mdhd_v0(1000, 500), hdlr(b"vide"), bx(b"minf", &stbl)].concat(),
    );
    let trak = bx(b"trak", &[tkhd_v0(true, 1, 500), mdia].concat());
    let data = build_mp4(&[mvhd_v0(1000, 500), trak].concat());

    let idx = read_keyframes_reader(&mut Cursor::new(&data), data.len() as u64).unwrap();
    assert_eq!(
        idx.keyframes,
        (0..5)
            .map(|i| Duration::from_millis(i * 100))
            .collect::<Vec<_>>()
    );
    assert_eq!(idx.duration, Some(Duration::from_millis(500)));
}

#[test]
fn mp4_skips_cover_track_and_picks_main_video_track() {
    let cover_stbl = bx(
        b"stbl",
        &[stsd_entry(b"jpeg"), stts_box(&[(1, 1000)]), stsz_box(1)].concat(),
    );
    let cover_trak = bx(
        b"trak",
        &[
            tkhd_v0(true, 1, 1000),
            bx(
                b"mdia",
                &[mdhd_v0(1000, 1000), hdlr(b"vide"), bx(b"minf", &cover_stbl)].concat(),
            ),
        ]
        .concat(),
    );

    let vid_stbl = bx(
        b"stbl",
        &[
            stsd_entry(b"avc1"),
            stts_box(&[(4, 500)]),
            stss_box(&[1, 3]),
            stsz_box(4),
        ]
        .concat(),
    );
    let vid_trak = bx(
        b"trak",
        &[
            tkhd_v0(true, 2, 2000),
            bx(
                b"mdia",
                &[mdhd_v0(1000, 2000), hdlr(b"vide"), bx(b"minf", &vid_stbl)].concat(),
            ),
        ]
        .concat(),
    );

    let data = build_mp4(&[mvhd_v0(1000, 2000), cover_trak, vid_trak].concat());
    let idx = read_keyframes_reader(&mut Cursor::new(&data), data.len() as u64).unwrap();
    assert_eq!(
        idx.keyframes,
        vec![Duration::ZERO, Duration::from_millis(1000)]
    );
}

#[test]
fn mp4_over_4gb_with_64bit_mdat_is_indexed_without_scanning_mdat() {
    struct SparseOver4Gb {
        ftyp: Vec<u8>,
        mdat_hdr: Vec<u8>,
        mdat_end: u64,
        moov: Vec<u8>,
        pos: u64,
    }
    impl Read for SparseOver4Gb {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let total = self.mdat_end + self.moov.len() as u64;
            if self.pos >= total {
                return Ok(0);
            }
            let n = buf.len().min((total - self.pos) as usize);
            for (i, slot) in buf[..n].iter_mut().enumerate() {
                let p = self.pos + i as u64;
                *slot = if p < self.ftyp.len() as u64 {
                    self.ftyp[p as usize]
                } else if p < self.ftyp.len() as u64 + self.mdat_hdr.len() as u64 {
                    self.mdat_hdr[(p - self.ftyp.len() as u64) as usize]
                } else if p >= self.mdat_end {
                    self.moov[(p - self.mdat_end) as usize]
                } else {
                    panic!("read inside 5 GiB mdat payload at {p}");
                };
            }
            self.pos += n as u64;
            Ok(n)
        }
    }
    impl Seek for SparseOver4Gb {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            let total = self.mdat_end + self.moov.len() as u64;
            let next = match pos {
                SeekFrom::Start(s) => s as i128,
                SeekFrom::Current(d) => self.pos as i128 + i128::from(d),
                SeekFrom::End(d) => total as i128 + i128::from(d),
            };
            self.pos = u64::try_from(next).map_err(|_| io::Error::other("neg seek"))?;
            Ok(self.pos)
        }
    }

    let ftyp = bx(b"ftyp", b"isom\0\0\0\0isom");
    let mdat_size: u64 = 5 * 1024 * 1024 * 1024;
    let mut mdat_hdr = 1u32.to_be_bytes().to_vec();
    mdat_hdr.extend_from_slice(b"mdat");
    mdat_hdr.extend_from_slice(&mdat_size.to_be_bytes());
    let mdat_end = ftyp.len() as u64 + mdat_size;

    let mut co64 = vec![0u8; 8];
    co64[4..8].copy_from_slice(&1u32.to_be_bytes());
    co64.extend_from_slice(&((ftyp.len() + 16) as u64 + 4_500_000_000).to_be_bytes());
    let stbl = bx(
        b"stbl",
        &[
            stsd_entry(b"hvc1"),
            stts_box(&[(3, 1000)]),
            stss_box(&[1, 3]),
            stsz_box(3),
            bx(b"co64", &co64),
        ]
        .concat(),
    );
    let mdia = bx(
        b"mdia",
        &[mdhd_v0(1000, 3000), hdlr(b"vide"), bx(b"minf", &stbl)].concat(),
    );
    let trak = bx(b"trak", &[tkhd_v0(true, 1, 3000), mdia].concat());
    let moov = bx(b"moov", &[mvhd_v0(1000, 3000), trak].concat());
    let total = mdat_end + moov.len() as u64;

    let mut reader = SparseOver4Gb {
        ftyp,
        mdat_hdr,
        mdat_end,
        moov,
        pos: 0,
    };
    let idx = read_keyframes_reader(&mut reader, total).unwrap();
    assert_eq!(
        idx.keyframes,
        vec![Duration::ZERO, Duration::from_millis(2000)]
    );
}

#[test]
fn fragmented_mp4_uses_mfra_or_simple_sidx_and_rejects_complex_cases() {
    let ftyp = bx(b"ftyp", b"iso5\0\0\0\0iso5");
    let stbl = bx(
        b"stbl",
        &[stsd_entry(b"avc1"), stts_box(&[]), stsz_box(0)].concat(),
    );
    let mdia = bx(
        b"mdia",
        &[mdhd_v0(1000, 0), hdlr(b"vide"), bx(b"minf", &stbl)].concat(),
    );
    let trak = bx(b"trak", &[tkhd_v0(true, 1, 0), mdia].concat());
    let mehd = full_bx(b"mehd", 0, [0; 3], &6000u32.to_be_bytes());
    let mvex = bx(b"mvex", &mehd);
    let moov = bx(b"moov", &[mvhd_v0(1000, 0), mvex, trak].concat());
    let moof = bx(b"moof", &[]);
    let mdat = bx(b"mdat", &[0u8; 16]);

    // 1. Simple sidx without mfra.
    let mut sidx_p = Vec::new();
    sidx_p.extend_from_slice(&1u32.to_be_bytes()); // ref_id = 1
    sidx_p.extend_from_slice(&1000u32.to_be_bytes()); // timescale = 1000
    sidx_p.extend_from_slice(&0u32.to_be_bytes()); // earliest = 0
    sidx_p.extend_from_slice(&0u32.to_be_bytes()); // first_offset
    sidx_p.extend_from_slice(&0u16.to_be_bytes()); // reserved
    sidx_p.extend_from_slice(&2u16.to_be_bytes()); // 2 refs
    for dur in [3000u32, 3000u32] {
        sidx_p.extend_from_slice(&100u32.to_be_bytes()); // type=0, size=100
        sidx_p.extend_from_slice(&dur.to_be_bytes());
        sidx_p.extend_from_slice(&(0x9000_0000u32).to_be_bytes()); // starts_with_SAP=1, SAP_type=1
    }
    let sidx = full_bx(b"sidx", 0, [0; 3], &sidx_p);
    let with_sidx = [ftyp.clone(), moov.clone(), sidx, moof.clone(), mdat.clone()].concat();
    let idx = read_keyframes_reader(&mut Cursor::new(&with_sidx), with_sidx.len() as u64).unwrap();
    assert_eq!(idx.keyframes, vec![Duration::ZERO, Duration::from_secs(3)]);
    assert_eq!(idx.duration, Some(Duration::from_secs(6)));

    // 2. Hierarchical sidx (reference_type = 1) -> NoIndex.
    let mut hier_p = Vec::new();
    hier_p.extend_from_slice(&1u32.to_be_bytes());
    hier_p.extend_from_slice(&1000u32.to_be_bytes());
    hier_p.extend_from_slice(&0u64.to_be_bytes());
    hier_p.extend_from_slice(&0u16.to_be_bytes());
    hier_p.extend_from_slice(&1u16.to_be_bytes());
    hier_p.extend_from_slice(&(0x8000_0100u32).to_be_bytes()); // reference_type=1
    hier_p.extend_from_slice(&6000u32.to_be_bytes());
    hier_p.extend_from_slice(&0x9000_0000u32.to_be_bytes());
    let hier = [
        ftyp.clone(),
        moov.clone(),
        full_bx(b"sidx", 0, [0; 3], &hier_p),
        moof.clone(),
        mdat.clone(),
    ]
    .concat();
    assert_eq!(
        read_keyframes_reader(&mut Cursor::new(&hier), hier.len() as u64),
        Err(IndexError::NoIndex)
    );

    // 3. mfra + tfra + mfro at the end.
    let mut tfra_p = Vec::new();
    tfra_p.extend_from_slice(&1u32.to_be_bytes()); // track_id = 1
    tfra_p.extend_from_slice(&0u32.to_be_bytes()); // 1-byte traf/trun/sample lengths
    tfra_p.extend_from_slice(&2u32.to_be_bytes()); // 2 entries
    for t in [0u32, 2500u32] {
        tfra_p.extend_from_slice(&t.to_be_bytes()); // time
        tfra_p.extend_from_slice(&0u32.to_be_bytes()); // moof_offset
        tfra_p.extend_from_slice(&[1, 1, 1]);
    }
    let tfra = full_bx(b"tfra", 0, [0; 3], &tfra_p);
    let mfra_size = (8 + tfra.len() + 16) as u32;
    let mfro = full_bx(b"mfro", 0, [0; 3], &mfra_size.to_be_bytes());
    let mfra = bx(b"mfra", &[tfra, mfro].concat());
    let with_mfra = [ftyp.clone(), moov.clone(), moof.clone(), mdat.clone(), mfra].concat();
    let idx = read_keyframes_reader(&mut Cursor::new(&with_mfra), with_mfra.len() as u64).unwrap();
    assert_eq!(
        idx.keyframes,
        vec![Duration::ZERO, Duration::from_millis(2500)]
    );

    // 4. Plain moof without sidx or mfra -> NoIndex.
    let bare = [ftyp, moov, moof, mdat].concat();
    assert_eq!(
        read_keyframes_reader(&mut Cursor::new(&bare), bare.len() as u64),
        Err(IndexError::NoIndex)
    );
}

#[test]
fn matroska_cues_at_end_through_seekhead_filters_video_track() {
    let ebml = mkv_el(0x1A45_DFA3, &mkv_el(0x4282, b"matroska"));
    // Info: TimestampScale = 1_000_000 (1ms), Duration = 10000.0 (10s)
    let mut dur_bytes = Vec::new();
    dur_bytes.extend_from_slice(&10_000.0f64.to_be_bytes());
    let info = mkv_el(
        0x1549_A966,
        &[mkv_uint(0x002A_D7B1, 1_000_000), mkv_el(0x4489, &dur_bytes)].concat(),
    );
    // Tracks: Track 1 audio (TrackType=2), Track 2 video (TrackType=1)
    let audio_entry = mkv_el(0xAE, &[mkv_uint(0xD7, 1), mkv_uint(0x83, 2)].concat());
    let video_entry = mkv_el(0xAE, &[mkv_uint(0xD7, 2), mkv_uint(0x83, 1)].concat());
    let tracks = mkv_el(0x1654_AE6B, &[audio_entry, video_entry].concat());
    let cluster = mkv_el(0x1F43_B675, &[0u8; 64]);

    let cue_pts = [
        // Audio-only CuePoint at 500ms -> must be ignored!
        mkv_el(
            0xBB,
            &[mkv_uint(0xB3, 500), mkv_el(0xB7, &mkv_uint(0xF7, 1))].concat(),
        ),
        // Video CuePoints at 0ms and 4000ms.
        mkv_el(
            0xBB,
            &[mkv_uint(0xB3, 0), mkv_el(0xB7, &mkv_uint(0xF7, 2))].concat(),
        ),
        mkv_el(
            0xBB,
            &[mkv_uint(0xB3, 4000), mkv_el(0xB7, &mkv_uint(0xF7, 2))].concat(),
        ),
    ]
    .concat();
    let cues = mkv_el(0x1C53_BB6B, &cue_pts);

    // Build SeekHead twice so we know exact relative offsets inside Segment.
    let make_seekhead = |cues_rel: u64| {
        let seek = mkv_el(
            0x4DBB,
            &[
                mkv_el(0x53AB, &0x1C53_BB6Bu32.to_be_bytes()),
                mkv_uint(0x53AC, cues_rel),
            ]
            .concat(),
        );
        mkv_el(0x114D_9B74, &seek)
    };
    let sh_len = make_seekhead(0).len() as u64;
    let cues_rel = sh_len + info.len() as u64 + tracks.len() as u64 + cluster.len() as u64;
    let seekhead = make_seekhead(cues_rel);
    assert_eq!(seekhead.len() as u64, sh_len);

    let seg_body = [seekhead, info, tracks, cluster, cues].concat();
    let file = [ebml, mkv_el(0x1853_8067, &seg_body)].concat();

    let idx = read_keyframes_reader(&mut Cursor::new(&file), file.len() as u64).unwrap();
    assert_eq!(idx.duration, Some(Duration::from_secs(10)));
    assert_eq!(idx.keyframes, vec![Duration::ZERO, Duration::from_secs(4)]);
}

#[test]
fn matroska_unknown_size_or_missing_cues_returns_no_index() {
    let ebml = mkv_el(0x1A45_DFA3, &mkv_el(0x4282, b"webm"));
    let tracks = mkv_el(
        0x1654_AE6B,
        &mkv_el(0xAE, &[mkv_uint(0xD7, 1), mkv_uint(0x83, 1)].concat()),
    );
    let cluster = mkv_el(0x1F43_B675, &[0u8; 32]);

    // Missing Cues
    let no_cues = [
        ebml.clone(),
        mkv_el(0x1853_8067, &[tracks.clone(), cluster.clone()].concat()),
    ]
    .concat();
    assert_eq!(
        read_keyframes_reader(&mut Cursor::new(&no_cues), no_cues.len() as u64),
        Err(IndexError::NoIndex)
    );

    // Unknown Segment size (0x01FFFFFFFFFFFFFF)
    let mut unknown_seg = ebml;
    unknown_seg.extend_from_slice(&[
        0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    ]);
    unknown_seg.extend_from_slice(&tracks);
    unknown_seg.extend_from_slice(&cluster);
    assert_eq!(
        read_keyframes_reader(&mut Cursor::new(&unknown_seg), unknown_seg.len() as u64),
        Err(IndexError::NoIndex)
    );
}

#[test]
fn hostile_and_truncated_inputs_never_panic() {
    assert_eq!(
        read_keyframes_reader(&mut Cursor::new(b""), 0),
        Err(IndexError::UnsupportedContainer)
    );
    assert_eq!(
        read_keyframes_reader(&mut Cursor::new(b"not a media file at all"), 23),
        Err(IndexError::UnsupportedContainer)
    );

    // MP4 with stts claiming u32::MAX entries inside an 8-byte payload.
    let fake_stts = full_bx(b"stts", 0, [0; 3], &u32::MAX.to_be_bytes());
    let stbl = bx(
        b"stbl",
        &[stsd_entry(b"avc1"), fake_stts, stsz_box(1)].concat(),
    );
    let mdia = bx(
        b"mdia",
        &[mdhd_v0(1000, 1000), hdlr(b"vide"), bx(b"minf", &stbl)].concat(),
    );
    let trak = bx(b"trak", &[tkhd_v0(true, 1, 1000), mdia].concat());
    let hostile = build_mp4(&[mvhd_v0(1000, 1000), trak].concat());
    for cut in 0..=hostile.len() {
        let res = read_keyframes_reader(&mut Cursor::new(&hostile[..cut]), cut as u64);
        assert!(res.is_err());
    }

    // MKV with bogus EBML sizes and truncated prefixes.
    let mkv_garbage = b"\x1A\x45\xDF\xA3\x80\x18\x53\x80\x67\x88\x11\x4D\x9B\x74\xFF\x00\x00";
    for cut in 0..=mkv_garbage.len() {
        let res = read_keyframes_reader(&mut Cursor::new(&mkv_garbage[..cut]), cut as u64);
        assert!(res.is_err());
    }
}

#[test]
fn hls_copied_playlist_groups_keyframes_handles_long_gaps_and_exact_sums() {
    // 1. Keyframes every 1 s over 10 s -> 4, 4, 2; target duration 4.
    let kf_1s: Vec<Duration> = (0..10).map(Duration::from_secs).collect();
    let pl = MediaPlaylist::copied(&kf_1s, Duration::from_secs(10)).unwrap();
    let durs: Vec<_> = pl.segments().iter().map(|s| s.duration).collect();
    assert_eq!(
        durs,
        vec![
            Duration::from_secs(4),
            Duration::from_secs(4),
            Duration::from_secs(2)
        ]
    );
    assert_eq!(pl.target_duration(), 4);
    assert_eq!(
        pl.segments().iter().map(|s| s.duration).sum::<Duration>(),
        pl.duration()
    );

    let text = pl.render(Some("init.mp4"), |i| format!("seg-{i}.m4s"));
    assert!(text.contains("#EXT-X-VERSION:6"));
    assert!(text.contains("#EXT-X-TARGETDURATION:4"));
    assert!(text.contains("#EXT-X-PLAYLIST-TYPE:VOD"));
    assert!(text.contains("#EXT-X-MAP:URI=\"init.mp4\""));
    assert!(text.contains("#EXT-X-ENDLIST"));

    // 2. NTSC 2.002 s GOPs over 10.010 s -> 4.004, 4.004, 2.002; target duration 5.
    let kf_ntsc: Vec<Duration> = (0..5).map(|i| Duration::from_millis(i * 2002)).collect();
    let pl_ntsc = MediaPlaylist::copied(&kf_ntsc, Duration::from_millis(10010)).unwrap();
    assert_eq!(
        pl_ntsc
            .segments()
            .iter()
            .map(|s| s.duration)
            .collect::<Vec<_>>(),
        vec![
            Duration::from_millis(4004),
            Duration::from_millis(4004),
            Duration::from_millis(2002),
        ]
    );
    assert_eq!(pl_ntsc.target_duration(), 5);

    // 3. Long keyframe gap (8.333333333 s) -> kept as single segment, target duration 9.
    let kf_long = vec![
        Duration::ZERO,
        Duration::new(8, 333_333_333),
        Duration::new(16, 666_666_667),
        Duration::from_secs(25),
    ];
    let pl_long = MediaPlaylist::copied(&kf_long, Duration::from_secs(30)).unwrap();
    assert_eq!(pl_long.segments().len(), 4);
    assert_eq!(pl_long.target_duration(), 9);
    assert_eq!(
        pl_long
            .segments()
            .iter()
            .map(|s| s.duration)
            .sum::<Duration>(),
        Duration::from_secs(30)
    );
    let m3u8 = pl_long.render(None, |i| format!("{i}.ts"));
    assert!(m3u8.contains("#EXT-X-VERSION:3"));
    assert!(!m3u8.contains("#EXT-X-MAP"));
    let parsed_sum: f64 = m3u8
        .lines()
        .filter_map(|l| l.strip_prefix("#EXTINF:"))
        .map(|rest| rest.trim_end_matches(',').parse::<f64>().unwrap())
        .sum();
    assert!((parsed_sum - 30.0).abs() < 1e-6, "parsed_sum={parsed_sum}");
}

#[test]
fn hls_transcoded_playlist_and_seek_lookup() {
    let pl = MediaPlaylist::transcoded(Duration::from_millis(5500)).unwrap();
    assert_eq!(
        pl.segments().iter().map(|s| s.duration).collect::<Vec<_>>(),
        vec![
            Duration::from_secs(2),
            Duration::from_secs(2),
            Duration::from_millis(1500),
        ]
    );
    assert_eq!(pl.target_duration(), 2);

    // Time -> segment -> time round-trip.
    assert_eq!(pl.segment_index_at(Duration::ZERO), Some(0));
    assert_eq!(pl.segment_index_at(Duration::from_millis(1999)), Some(0));
    assert_eq!(pl.segment_index_at(Duration::from_secs(2)), Some(1));
    assert_eq!(pl.segment_index_at(Duration::from_millis(4500)), Some(2));
    assert_eq!(pl.segment_index_at(pl.duration()), None);
    assert_eq!(pl.segment_at(pl.duration()), None);
    assert_eq!(pl.segment_index_at(Duration::from_secs(10)), None);
    assert_eq!(pl.segment_time(0), Some(Duration::ZERO));
    assert_eq!(pl.segment_time(1), Some(Duration::from_secs(2)));
    assert_eq!(pl.segment_time(2), Some(Duration::from_secs(4)));
    assert_eq!(pl.segment(3), None);

    // Exact multiple of 2 s has no trailing 0 s segment.
    let even = MediaPlaylist::transcoded(Duration::from_secs(6)).unwrap();
    assert_eq!(even.segments().len(), 3);
}

#[test]
fn multivariant_playlist_includes_codecs_resolution_fps_and_webvtt() {
    let profile =
        DeviceProfile::from_protocol_info("http-get:*:video/mp4:*,http-get:*:audio/mp4:*");
    let media = CastMedia {
        container: Container::Mp4,
        duration: Some(60.0),
        video: Some(VideoStream {
            ff_index: Some(0),
            codec: VideoCodec::H264,
            profile: Some("High".into()),
            bit_depth: 8,
            width: 1920,
            height: 1080,
            fps: Some(23.976),
            hdr: Hdr::Sdr,
        }),
        audio: vec![AudioStream {
            id: 1,
            ff_index: Some(1),
            codec: AudioCodec::Aac,
            channels: 2,
            default: true,
        }],
        subtitles: vec![SubtitleStream {
            id: 2,
            ff_index: Some(2),
            codec: SubCodec::Srt,
            external: false,
            external_path: None,
            default: true,
        }],
    };
    let caps = EncoderCaps::new(HwSupport::FULL, HwSupport::NONE, HwSupport::NONE);
    let plan = decide(&media, &profile, &CastPrefs::default(), &caps).unwrap();
    assert_eq!(plan.mode, CastMode::Direct);

    // Without container config, CODECS is omitted rather than guessed; copied bandwidth uses
    // the conservative 2.0x peak factor (30 MB * 8 / 60s = 4 Mbps avg -> 8 Mbps peak).
    let no_cfg = StreamVariant::from_plan(&plan, &media, "video.m3u8", 30_000_000);
    assert_eq!(no_cfg.codecs, None);
    assert_eq!(no_cfg.bandwidth, 8_000_000);

    // With real container config from KeyframeIndex, exact RFC 6381 codecs are emitted.
    let idx = KeyframeIndex {
        keyframes: vec![Duration::ZERO],
        duration: Some(Duration::from_secs(60)),
        video_codec: Some("avc1.640033".into()),
        audio_codecs: vec![Some("mp4a.40.2".into())],
    };
    let variant =
        StreamVariant::from_plan_with_index(&plan, &media, Some(&idx), "video.m3u8", 30_000_000);
    let mut master = MultivariantPlaylist {
        variants: vec![variant],
        subtitles: vec![SubtitleRendition {
            name: "English \"CC\"".into(),
            language: Some("en".into()),
            default: true,
            autoselect: true,
            uri: "subs_en.m3u8".into(),
        }],
        independent_segments: false,
    };
    let rendered = master.render();
    assert!(rendered.contains("#EXTM3U"));
    assert!(!rendered.contains("#EXT-X-INDEPENDENT-SEGMENTS"));
    assert!(rendered.contains("#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"English CC\",DEFAULT=YES,AUTOSELECT=YES,FORCED=NO,LANGUAGE=\"en\",URI=\"subs_en.m3u8\""));
    assert!(rendered.contains("CODECS=\"avc1.640033,mp4a.40.2\""));
    assert!(rendered.contains("RESOLUTION=1920x1080"));
    assert!(rendered.contains("FRAME-RATE=23.976"));
    assert!(rendered.contains("SUBTITLES=\"subs\""));
    assert!(rendered.ends_with("video.m3u8\n"));

    master.independent_segments = true;
    assert!(master.render().contains("#EXT-X-INDEPENDENT-SEGMENTS"));

    // Transcoded HEVC 10-bit variant capped to 1080p: profile/level not fixed by encoder -> no CODECS.
    let mut hdr_media = media.clone();
    hdr_media.video.as_mut().unwrap().width = 3840;
    hdr_media.video.as_mut().unwrap().height = 2160;
    hdr_media.video.as_mut().unwrap().codec = VideoCodec::Hevc;
    hdr_media.video.as_mut().unwrap().bit_depth = 10;
    hdr_media.video.as_mut().unwrap().hdr = Hdr::Hdr10;
    let conv_plan = decide(
        &hdr_media,
        &profile,
        &CastPrefs {
            quality: Quality::P1080,
            ..Default::default()
        },
        &caps,
    )
    .unwrap();
    let conv_var =
        StreamVariant::from_plan_with_index(&conv_plan, &hdr_media, Some(&idx), "conv.m3u8", 0);
    assert_eq!(conv_var.resolution, Some((1920, 1080)));
    assert_eq!(conv_var.codecs, None);
}

#[test]
fn mp4_reordered_bframes_and_mid_frame_edit_align_to_earliest_kept_pts() {
    // Replicate B-frame reordering where sample 1 (P) has a later PTS than samples 2 and 3 (B):
    // sample 0 (keyframe): dts=0, ctts=+1024 -> pts=1024 (< 1792, discarded)
    // sample 1 (P):        dts=512, ctts=+2048 -> pts=2560 (>= 1792)
    // sample 2 (B):        dts=1024, ctts=+512 -> pts=1536 (< 1792, discarded)
    // sample 3 (B):        dts=1536, ctts=+512 -> pts=2048 (>= 1792, earliest kept!)
    // sample 4 (keyframe): dts=2048, ctts=+1024 -> pts=3072
    // Edit media_time=1792 -> origin must be 2048 (not 2560), so keyframe 4 is at 1024 ticks.
    let stbl = bx(
        b"stbl",
        &[
            stsd_entry(b"avc1"),
            stts_box(&[(5, 512)]),
            ctts_box(0, &[(1, 1024), (1, 2048), (2, 512), (1, 1024)]),
            stss_box(&[1, 5]),
            stsz_box(5),
        ]
        .concat(),
    );
    let mdia = bx(
        b"mdia",
        &[mdhd_v0(12800, 2560), hdlr(b"vide"), bx(b"minf", &stbl)].concat(),
    );
    let edts = bx(b"edts", &elst_v0(&[(2048, 1792, 1)]));
    let trak = bx(b"trak", &[tkhd_v0(true, 1, 2048), edts, mdia].concat());
    let data = build_mp4(&[mvhd_v0(12800, 2048), trak].concat());

    let idx = read_keyframes_reader(&mut Cursor::new(&data), data.len() as u64).unwrap();
    assert_eq!(idx.keyframes, vec![Duration::from_millis(80)]);

    // Also test a later keyframe whose PTS is earlier than a preceding keyframe's PTS when
    // reordered across an edit boundary (`seg_dur` clips the higher PTS keyframe, keeps the lower).
    // sample 0 (keyframe): dts=0, ctts=+2000 -> pts=2000 (>= media_end=1500!)
    // sample 1 (keyframe): dts=500, ctts=+500 -> pts=1000 (< media_end=1500!)
    let stbl2 = bx(
        b"stbl",
        &[
            stsd_entry(b"avc1"),
            stts_box(&[(2, 500)]),
            ctts_box(1, &[(1, 2000), (1, 500)]),
            stss_box(&[1, 2]),
            stsz_box(2),
        ]
        .concat(),
    );
    let mdia2 = bx(
        b"mdia",
        &[mdhd_v0(1000, 1000), hdlr(b"vide"), bx(b"minf", &stbl2)].concat(),
    );
    let edts2 = bx(b"edts", &elst_v0(&[(1500, 0, 1)]));
    let trak2 = bx(b"trak", &[tkhd_v0(true, 1, 1500), edts2, mdia2].concat());
    let data2 = build_mp4(&[mvhd_v0(1000, 1500), trak2].concat());

    let idx2 = read_keyframes_reader(&mut Cursor::new(&data2), data2.len() as u64).unwrap();
    assert_eq!(idx2.keyframes, vec![Duration::ZERO]);
}

#[test]
fn mp4_ctts_v0_negative_offsets_are_read_as_signed() {
    // Version 0 ctts with -40 (0xFFFFFFD8) stored as signed 32-bit, matching writers and FFmpeg.
    let stbl = bx(
        b"stbl",
        &[
            stsd_entry(b"hvc1"),
            stts_box(&[(4, 100)]),
            ctts_box(0, &[(1, 0), (1, 200), (1, 0), (1, -40)]),
            stss_box(&[1, 4]),
            stsz_box(4),
        ]
        .concat(),
    );
    let mdia = bx(
        b"mdia",
        &[mdhd_v0(1000, 400), hdlr(b"vide"), bx(b"minf", &stbl)].concat(),
    );
    let trak = bx(b"trak", &[tkhd_v0(true, 1, 400), mdia].concat());
    let data = build_mp4(&[mvhd_v0(1000, 400), trak].concat());

    let idx = read_keyframes_reader(&mut Cursor::new(&data), data.len() as u64).unwrap();
    // Sample 3: dts=300, ctts=-40 -> pts=260 ms.
    assert_eq!(
        idx.keyframes,
        vec![Duration::ZERO, Duration::from_millis(260)]
    );
}

#[test]
fn mp4_hostile_many_edits_times_many_keyframes_returns_no_index_quickly() {
    // 4,096 identical edits each spanning 300 keyframes = 1,228,800 (> MAX_KEYFRAMES).
    let kf_samples: Vec<u32> = (1..=300).collect();
    let stbl = bx(
        b"stbl",
        &[
            stsd_entry(b"avc1"),
            stts_box(&[(300, 100)]),
            stss_box(&kf_samples),
            stsz_box(300),
        ]
        .concat(),
    );
    let mdia = bx(
        b"mdia",
        &[mdhd_v0(1000, 30_000), hdlr(b"vide"), bx(b"minf", &stbl)].concat(),
    );
    let edits = vec![(30_000u32, 0i32, 1i16); 4096];
    let edts = bx(b"edts", &elst_v0(&edits));
    let trak = bx(b"trak", &[tkhd_v0(true, 1, 30_000), edts, mdia].concat());
    let data = build_mp4(&[mvhd_v0(1000, 30_000), trak].concat());

    assert_eq!(
        read_keyframes_reader(&mut Cursor::new(&data), data.len() as u64),
        Err(IndexError::NoIndex)
    );
}

#[test]
fn fragmented_mp4_sidx_rescales_timescale_for_edit_list() {
    let ftyp = bx(b"ftyp", b"iso5\0\0\0\0iso5");
    let stbl = bx(
        b"stbl",
        &[stsd_entry(b"avc1"), stts_box(&[]), stsz_box(0)].concat(),
    );
    // Track media_timescale = 90_000, edit trims first 1.0 s (media_time = 90_000).
    let mdia = bx(
        b"mdia",
        &[mdhd_v0(90_000, 0), hdlr(b"vide"), bx(b"minf", &stbl)].concat(),
    );
    let edts = bx(b"edts", &elst_v0(&[(3000, 90_000, 1)]));
    let trak = bx(b"trak", &[tkhd_v0(true, 1, 0), edts, mdia].concat());
    let mehd = full_bx(b"mehd", 0, [0; 3], &3000u32.to_be_bytes());
    let mvex = bx(b"mvex", &mehd);
    let moov = bx(b"moov", &[mvhd_v0(1000, 0), mvex, trak].concat());

    // sidx timescale = 1000, keyframes at 0 ms (trimmed) and 3000 ms (-> 2.0 s after 1.0 s trim).
    let mut sidx_p = Vec::new();
    sidx_p.extend_from_slice(&1u32.to_be_bytes()); // ref_id = 1
    sidx_p.extend_from_slice(&1000u32.to_be_bytes()); // timescale = 1000
    sidx_p.extend_from_slice(&0u32.to_be_bytes()); // earliest = 0
    sidx_p.extend_from_slice(&0u32.to_be_bytes());
    sidx_p.extend_from_slice(&0u16.to_be_bytes());
    sidx_p.extend_from_slice(&2u16.to_be_bytes());
    for dur in [3000u32, 1000u32] {
        sidx_p.extend_from_slice(&100u32.to_be_bytes());
        sidx_p.extend_from_slice(&dur.to_be_bytes());
        sidx_p.extend_from_slice(&0x9000_0000u32.to_be_bytes());
    }
    let data = [
        ftyp,
        moov,
        full_bx(b"sidx", 0, [0; 3], &sidx_p),
        bx(b"moof", &[]),
        bx(b"mdat", &[0u8; 16]),
    ]
    .concat();

    let idx = read_keyframes_reader(&mut Cursor::new(&data), data.len() as u64).unwrap();
    assert_eq!(idx.keyframes, vec![Duration::from_secs(2)]);
}

#[test]
fn matroska_cues_exceeding_max_keyframes_returns_no_index() {
    // 1_000_001 minimal EBML Void elements inside Cues (3 bytes each = ~3 MB).
    let mut body = Vec::with_capacity((super::keyframes::MAX_KEYFRAMES + 1) * 3);
    for _ in 0..=super::keyframes::MAX_KEYFRAMES {
        body.extend_from_slice(&[0xEC, 0x81, 0x00]);
    }
    assert_eq!(
        super::matroska::parse_cues(&body, 1, 1_000_000),
        Err(IndexError::NoIndex)
    );
}

#[test]
fn hls_copied_refuses_late_first_keyframe_and_transcoded_bounds_duration() {
    // Finding 8: first keyframe > 10 ms tolerance is refused so caller re-encodes.
    assert_eq!(
        MediaPlaylist::copied(
            &[Duration::from_millis(33), Duration::from_secs(4)],
            Duration::from_secs(8)
        ),
        None
    );
    assert_eq!(
        MediaPlaylist::copied(
            &[Duration::from_millis(500), Duration::from_secs(4)],
            Duration::from_secs(8)
        ),
        None
    );
    // Within 10 ms container rounding tolerance is accepted and segment 0 starts at zero.
    let ok = MediaPlaylist::copied(
        &[Duration::from_millis(5), Duration::from_secs(4)],
        Duration::from_secs(8),
    )
    .unwrap();
    assert_eq!(ok.segment_time(0), Some(Duration::ZERO));

    // Finding 4: hostile declared duration returns None without allocating.
    assert_eq!(MediaPlaylist::transcoded(Duration::MAX), None);
    assert_eq!(
        MediaPlaylist::transcoded(Duration::from_secs(2 * 1_000_001)),
        None
    );
}

#[test]
fn codec_strings_extracted_from_avcc_hvcc_esds_and_mkv_without_guessing() {
    // 1. MP4 with avcC (High L5.1) + esds (HE-AAC mp4a.40.5)
    let avcc = bx(b"avcC", &[0x01, 0x64, 0x00, 0x33, 0xFF]);
    let mut vid_entry_payload = vec![0u8; 78];
    vid_entry_payload.extend(avcc);
    let vid_stsd = full_bx(
        b"stsd",
        0,
        [0; 3],
        &[1u32.to_be_bytes().to_vec(), bx(b"avc1", &vid_entry_payload)].concat(),
    );
    let vid_stbl = bx(
        b"stbl",
        &[vid_stsd, stts_box(&[(2, 1000)]), stsz_box(2)].concat(),
    );
    let vid_trak = bx(
        b"trak",
        &[
            tkhd_v0(true, 1, 2000),
            bx(
                b"mdia",
                &[mdhd_v0(1000, 2000), hdlr(b"vide"), bx(b"minf", &vid_stbl)].concat(),
            ),
        ]
        .concat(),
    );

    // esds with oti=0x40 and AudioSpecificConfig [0x29, 0x10] -> aot = 5 (HE-AAC)
    let asc = [0x29u8, 0x10];
    let dsi = [vec![0x05, asc.len() as u8], asc.to_vec()].concat();
    let dcd_body = [vec![0x40u8], vec![0u8; 12], dsi].concat();
    let dcd = [vec![0x04, dcd_body.len() as u8], dcd_body].concat();
    let es_body = [vec![0x00, 0x02, 0x00], dcd].concat();
    let esds = full_bx(
        b"esds",
        0,
        [0; 3],
        &[vec![0x03, es_body.len() as u8], es_body].concat(),
    );
    let mut aud_entry_payload = vec![0u8; 28];
    aud_entry_payload.extend(esds);
    let aud_stsd = full_bx(
        b"stsd",
        0,
        [0; 3],
        &[1u32.to_be_bytes().to_vec(), bx(b"mp4a", &aud_entry_payload)].concat(),
    );
    let aud_stbl = bx(
        b"stbl",
        &[aud_stsd, stts_box(&[(2, 1024)]), stsz_box(2)].concat(),
    );
    let aud_trak = bx(
        b"trak",
        &[
            tkhd_v0(true, 2, 2048),
            bx(
                b"mdia",
                &[mdhd_v0(48000, 2048), hdlr(b"soun"), bx(b"minf", &aud_stbl)].concat(),
            ),
        ]
        .concat(),
    );

    let mp4 = build_mp4(&[mvhd_v0(1000, 2000), vid_trak, aud_trak].concat());
    let idx = read_keyframes_reader(&mut Cursor::new(&mp4), mp4.len() as u64).unwrap();
    assert_eq!(idx.video_codec.as_deref(), Some("avc1.640033"));
    assert_eq!(idx.audio_codecs, vec![Some("mp4a.40.5".to_string())]);

    // 2. hvcC (Main 10 L5.0, compat 0x20000000 -> 4, constraint 0x90) + zeroed hvcC guard
    let hvcc_bytes = [
        0x01, 0x02, 0x20, 0x00, 0x00, 0x00, 0x90, 0x00, 0x00, 0x00, 0x00, 0x00, 0x96, 0xF0, 0x00,
        0xFC, 0xFD, 0xFA, 0xFA, 0x00, 0x00, 0x0F, 0x04,
    ];
    assert_eq!(
        super::codecs::hvcc_codec_string("hvc1", &hvcc_bytes).as_deref(),
        Some("hvc1.2.4.L150.90")
    );
    assert_eq!(
        super::codecs::hvcc_codec_string("hvc1", &[1u8; 23].map(|_| 0)).as_deref(),
        None
    );

    // 3. MKV with V_MPEG4/ISO/AVC + A_AAC CodecPrivate
    let ebml = mkv_el(0x1A45_DFA3, &mkv_el(0x4282, b"matroska"));
    let vid_priv = [0x01u8, 0x64, 0x00, 0x1F, 0xFF];
    let aud_priv = [0x12u8, 0x08]; // aot = 2 (AAC-LC)
    let tracks = mkv_el(
        0x1654_AE6B,
        &[
            mkv_el(
                0xAE,
                &[
                    mkv_uint(0xD7, 1),
                    mkv_uint(0x83, 1),
                    mkv_el(0x86, b"V_MPEG4/ISO/AVC"),
                    mkv_el(0x63A2, &vid_priv),
                ]
                .concat(),
            ),
            mkv_el(
                0xAE,
                &[
                    mkv_uint(0xD7, 2),
                    mkv_uint(0x83, 2),
                    mkv_el(0x86, b"A_AAC"),
                    mkv_el(0x63A2, &aud_priv),
                ]
                .concat(),
            ),
        ]
        .concat(),
    );
    let cues = mkv_el(
        0x1C53_BB6B,
        &mkv_el(
            0xBB,
            &[mkv_uint(0xB3, 0), mkv_el(0xB7, &mkv_uint(0xF7, 1))].concat(),
        ),
    );
    let mkv = [ebml, mkv_el(0x1853_8067, &[tracks, cues].concat())].concat();
    let mkv_idx = read_keyframes_reader(&mut Cursor::new(&mkv), mkv.len() as u64).unwrap();
    assert_eq!(mkv_idx.video_codec.as_deref(), Some("avc1.64001F"));
    assert_eq!(mkv_idx.audio_codecs, vec![Some("mp4a.40.2".to_string())]);
}
