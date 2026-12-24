use std::io::{Read, Seek};
use std::time::Duration;

use crate::common::binary::bmff::{BoxHdr, MAX_STEPS, box_header, children};
use crate::common::binary::bytes::be32;
use crate::common::binary::read_at;

use super::codecs::{avcc_codec_string, esds_codec_string, hvcc_codec_string};
use super::keyframes::{
    IndexError, KeyframeIndex, MAX_INDEX_BOX_BYTES, MAX_KEYFRAMES, MAX_SMALL_BOX_BYTES,
    finish_keyframes, ticks_to_duration,
};

const MAX_TABLE_ENTRIES: usize = 2_000_000;
const MAX_MP4_SAMPLES: u64 = 10_000_000;
const MAX_ELST_ENTRIES: usize = 4096;

#[derive(Clone, Copy)]
struct SttsRun {
    count: u32,
    delta: u32,
}

#[derive(Clone, Copy)]
struct CttsRun {
    count: u32,
    offset: i32,
}

#[derive(Clone, Copy)]
struct ElstEntry {
    segment_duration: u64,
    media_time: i64,
    rate_int: i16,
}

struct VideoTrackBoxes {
    enabled: bool,
    track_id: u32,
    tkhd_duration: Option<u64>,
    media_timescale: u32,
    mdhd_duration: Option<u64>,
    is_cover_kind: bool,
    video_codec: Option<String>,
    sample_count: Option<u64>,
    stts: Option<BoxHdr>,
    ctts: Option<BoxHdr>,
    stss: Option<BoxHdr>,
    elst: Option<BoxHdr>,
}

struct TopLevelBoxes {
    moov: BoxHdr,
    first_sidx: Option<BoxHdr>,
    sidx_count: usize,
    saw_moof: bool,
}

pub(super) fn read_mp4_keyframes<R: Read + Seek>(
    r: &mut R,
    len: u64,
) -> Result<KeyframeIndex, IndexError> {
    let top = scan_top_level(r, len).ok_or(IndexError::NoIndex)?;
    let moov_kids = children(r, top.moov.content(), top.moov.end(), len, &mut 0, 128);
    let mvhd = moov_kids
        .iter()
        .find(|k| &k.kind == b"mvhd")
        .ok_or(IndexError::NoIndex)?;
    let (movie_timescale, mvhd_duration) = parse_mvhd(r, mvhd, len).ok_or(IndexError::NoIndex)?;
    let mehd_duration = parse_mvex_mehd(r, &moov_kids, len);

    let track = pick_video_track(r, &moov_kids, len).ok_or(IndexError::NoIndex)?;
    if track.media_timescale == 0 {
        return Err(IndexError::NoIndex);
    }

    let elst = match track.elst {
        Some(b) => parse_elst(r, &b, len)?,
        None => Vec::new(),
    };

    let movie_dur = mehd_duration
        .or(mvhd_duration)
        .or(track.tkhd_duration)
        .and_then(|d| ticks_to_duration(u128::from(d), movie_timescale));
    let audio_codecs = read_audio_codecs(r, &moov_kids, len);

    let is_fragmented = top.saw_moof
        || (mehd_duration.is_some() && track.sample_count.unwrap_or(0) == 0)
        || (moov_kids.iter().any(|k| &k.kind == b"mvex") && track.sample_count.unwrap_or(0) == 0);

    if is_fragmented {
        return read_fragmented(
            r,
            len,
            &top,
            &track,
            movie_timescale,
            movie_dur,
            &elst,
            audio_codecs,
        );
    }

    let stts_box = track.stts.ok_or(IndexError::NoIndex)?;
    let stts = parse_stts(r, &stts_box, len)?;
    let stts_samples: u64 = stts
        .iter()
        .try_fold(0u64, |acc, e| acc.checked_add(u64::from(e.count)))
        .ok_or(IndexError::NoIndex)?;
    if stts_samples == 0 || stts_samples > MAX_MP4_SAMPLES {
        return Err(IndexError::NoIndex);
    }

    let total_samples = match track.sample_count {
        Some(0) | None => stts_samples,
        Some(n) => n.min(stts_samples),
    };
    if total_samples == 0 {
        return Err(IndexError::NoIndex);
    }

    let ctts = match track.ctts {
        Some(b) => parse_ctts(r, &b, len)?,
        None => Vec::new(),
    };

    // Absent `stss` means every sample is a sync sample (intra-only tracks).
    let key_indices: Vec<u64> = match track.stss {
        Some(b) => parse_stss(r, &b, total_samples, len)?,
        None => {
            if total_samples as usize > MAX_KEYFRAMES {
                return Err(IndexError::NoIndex);
            }
            (0..total_samples).collect()
        }
    };

    let (mut raw_pts, total_stts_ticks) = sample_raw_pts(&key_indices, &stts, &ctts)?;

    let keyframes = apply_elst(
        &mut raw_pts,
        &elst,
        movie_timescale,
        track.media_timescale,
        Some((&stts, &ctts)),
    )?;

    let elst_dur = elst_duration(&elst, movie_timescale);
    let mdhd_dur = track
        .mdhd_duration
        .and_then(|d| ticks_to_duration(u128::from(d), track.media_timescale));
    let stts_dur = ticks_to_duration(total_stts_ticks, track.media_timescale);
    let duration = movie_dur.or(elst_dur).or(mdhd_dur).or(stts_dur);

    finish_keyframes(keyframes, duration, track.video_codec, audio_codecs)
}

/// Scans top-level boxes just far enough to find `moov`, optional `sidx`, and detect `moof`
/// without scanning through fragments once `moov` is known.
fn scan_top_level<R: Read + Seek>(r: &mut R, len: u64) -> Option<TopLevelBoxes> {
    let mut pos = 0u64;
    let mut steps = 0usize;
    let mut moov = None;
    let mut first_sidx = None;
    let mut sidx_count = 0usize;
    let mut saw_moof = false;
    let mut after_moov = 0usize;

    while pos < len && steps < MAX_STEPS {
        steps += 1;
        let h = box_header(r, pos, len, len)?;
        if h.end() > len {
            break;
        }
        match &h.kind {
            b"moov" => {
                moov = Some(h);
            }
            b"sidx" => {
                sidx_count += 1;
                if first_sidx.is_none() {
                    first_sidx = Some(h);
                }
            }
            b"moof" => {
                saw_moof = true;
                if moov.is_some() {
                    break;
                }
            }
            b"mdat" if moov.is_some() => {
                // Non-fragmented `moov`-first MP4 places `mdat` after `moov`.
                break;
            }
            _ => {}
        }
        if moov.is_some() {
            after_moov += 1;
            if after_moov > 16 {
                break;
            }
        }
        pos = h.end();
    }

    Some(TopLevelBoxes {
        moov: moov?,
        first_sidx,
        sidx_count,
        saw_moof,
    })
}

fn parse_mvhd<R: Read + Seek>(r: &mut R, mvhd: &BoxHdr, len: u64) -> Option<(u32, Option<u64>)> {
    let pos = mvhd.content();
    let version = read_at(r, pos, 1, mvhd.end().min(len))?[0];
    match version {
        0 => {
            let data = read_at(r, pos + 12, 8, mvhd.end().min(len))?;
            let scale = be32(&data, 0)?;
            let dur = be32(&data, 4)?;
            let dur = (dur != 0 && dur != u32::MAX).then_some(u64::from(dur));
            Some((scale, dur))
        }
        1 => {
            let data = read_at(r, pos + 20, 12, mvhd.end().min(len))?;
            let scale = be32(&data, 0)?;
            let dur = u64::from_be_bytes(data[4..12].try_into().ok()?);
            let dur = (dur != 0 && dur != u64::MAX).then_some(dur);
            Some((scale, dur))
        }
        _ => None,
    }
}

fn parse_mvex_mehd<R: Read + Seek>(r: &mut R, moov_kids: &[BoxHdr], len: u64) -> Option<u64> {
    let mvex = moov_kids.iter().find(|k| &k.kind == b"mvex")?;
    let kids = children(r, mvex.content(), mvex.end(), len, &mut 0, 32);
    let mehd = kids.iter().find(|k| &k.kind == b"mehd")?;
    let pos = mehd.content();
    let end = mehd.end().min(len);
    let version = read_at(r, pos, 1, end)?[0];
    match version {
        0 => {
            let data = read_at(r, pos + 4, 4, end)?;
            let d = be32(&data, 0)?;
            (d > 0 && d != u32::MAX).then_some(u64::from(d))
        }
        1 => {
            let data = read_at(r, pos + 4, 8, end)?;
            let d = u64::from_be_bytes(data.try_into().ok()?);
            (d > 0 && d != u64::MAX).then_some(d)
        }
        _ => None,
    }
}

fn pick_video_track<R: Read + Seek>(
    r: &mut R,
    moov_kids: &[BoxHdr],
    len: u64,
) -> Option<VideoTrackBoxes> {
    let mut best: Option<VideoTrackBoxes> = None;
    let mut steps = 0usize;
    for trak in moov_kids.iter().filter(|k| &k.kind == b"trak") {
        let Some(cand) = read_video_trak(r, trak, len, &mut steps) else {
            continue;
        };
        let is_better = match &best {
            None => true,
            Some(prev) => track_priority(&cand) > track_priority(prev),
        };
        if is_better {
            best = Some(cand);
        }
    }
    best
}

fn track_priority(t: &VideoTrackBoxes) -> (bool, bool, bool) {
    let non_cover = !(t.is_cover_kind && t.sample_count == Some(1));
    let multi_sample = t.sample_count.is_some_and(|n| n > 1);
    (non_cover, t.enabled, multi_sample)
}

fn read_video_trak<R: Read + Seek>(
    r: &mut R,
    trak: &BoxHdr,
    len: u64,
    steps: &mut usize,
) -> Option<VideoTrackBoxes> {
    let kids = children(r, trak.content(), trak.end(), len, steps, 32);
    let tkhd = kids.iter().find(|k| &k.kind == b"tkhd")?;
    let (enabled, track_id, tkhd_duration) = parse_tkhd(r, tkhd, len)?;

    let mdia = kids.iter().find(|k| &k.kind == b"mdia")?;
    let mdia_kids = children(r, mdia.content(), mdia.end(), len, steps, 16);
    let hdlr = mdia_kids.iter().find(|k| &k.kind == b"hdlr")?;
    let h = read_at(r, hdlr.content(), 12, hdlr.end().min(len))?;
    if &h[8..12] != b"vide" {
        return None;
    }

    let mdhd = mdia_kids.iter().find(|k| &k.kind == b"mdhd")?;
    let (media_timescale, mdhd_duration) = parse_mvhd(r, mdhd, len)?;

    let minf = mdia_kids.iter().find(|k| &k.kind == b"minf")?;
    let minf_kids = children(r, minf.content(), minf.end(), len, steps, 16);
    let stbl = minf_kids.iter().find(|k| &k.kind == b"stbl")?;
    let stbl_kids = children(r, stbl.content(), stbl.end(), len, steps, 32);

    let stsd = stbl_kids.iter().find(|k| &k.kind == b"stsd");
    let first_entry =
        stsd.and_then(|box_hdr| box_header(r, box_hdr.content() + 8, box_hdr.end(), len));
    let is_cover_kind = first_entry.is_some_and(|e| matches!(&e.kind, b"jpeg" | b"mjpg" | b"png "));
    let video_codec = stsd
        .zip(first_entry)
        .and_then(|(s, e)| video_sample_entry_codec(r, s, &e, len, steps));

    let sample_count = stbl_kids
        .iter()
        .find(|k| &k.kind == b"stsz" || &k.kind == b"stz2")
        .and_then(|b| read_at(r, b.content() + 8, 4, b.end().min(len)))
        .and_then(|d| be32(&d, 0))
        .map(u64::from);

    let elst = kids.iter().find(|k| &k.kind == b"edts").and_then(|edts| {
        children(r, edts.content(), edts.end(), len, steps, 8)
            .into_iter()
            .find(|k| &k.kind == b"elst")
    });

    let find = |kind: &[u8; 4]| stbl_kids.iter().find(|k| &k.kind == kind).copied();
    Some(VideoTrackBoxes {
        enabled,
        track_id,
        tkhd_duration,
        media_timescale,
        mdhd_duration,
        is_cover_kind,
        video_codec,
        sample_count,
        stts: find(b"stts"),
        ctts: find(b"ctts"),
        stss: find(b"stss"),
        elst,
    })
}

fn video_sample_entry_codec<R: Read + Seek>(
    r: &mut R,
    stsd: &BoxHdr,
    entry: &BoxHdr,
    len: u64,
    steps: &mut usize,
) -> Option<String> {
    if entry.end() > stsd.end() || entry.content().checked_add(78)? > entry.end() {
        return None;
    }
    let prefix = std::str::from_utf8(&entry.kind).ok()?;
    let target_box = match &entry.kind {
        b"avc1" | b"avc2" | b"avc3" | b"avc4" => b"avcC",
        b"hvc1" | b"hev1" => b"hvcC",
        _ => return None,
    };
    let kids = children(r, entry.content() + 78, entry.end(), len, steps, 32);
    let cfg = kids.iter().find(|k| &k.kind == target_box)?;
    let data = read_small_box(r, cfg, len)?;
    if target_box == b"avcC" {
        avcc_codec_string(prefix, &data)
    } else {
        hvcc_codec_string(prefix, &data)
    }
}

fn read_small_box<R: Read + Seek>(r: &mut R, box_hdr: &BoxHdr, len: u64) -> Option<Vec<u8>> {
    let payload_len = box_hdr.end().checked_sub(box_hdr.content())?;
    if payload_len == 0 || payload_len > MAX_SMALL_BOX_BYTES {
        return None;
    }
    read_at(r, box_hdr.content(), payload_len, len)
}

fn read_audio_codecs<R: Read + Seek>(
    r: &mut R,
    moov_kids: &[BoxHdr],
    len: u64,
) -> Vec<Option<String>> {
    let mut out = Vec::new();
    let mut steps = 0usize;
    for trak in moov_kids.iter().filter(|k| &k.kind == b"trak") {
        let kids = children(r, trak.content(), trak.end(), len, &mut steps, 32);
        let Some(mdia) = kids.iter().find(|k| &k.kind == b"mdia") else {
            continue;
        };
        let mdia_kids = children(r, mdia.content(), mdia.end(), len, &mut steps, 16);
        let Some(hdlr) = mdia_kids.iter().find(|k| &k.kind == b"hdlr") else {
            continue;
        };
        let Some(h) = read_at(r, hdlr.content(), 12, hdlr.end().min(len)) else {
            continue;
        };
        if &h[8..12] != b"soun" {
            continue;
        }
        let codec = read_audio_trak_codec(r, &mdia_kids, len, &mut steps);
        out.push(codec);
    }
    out
}

fn read_audio_trak_codec<R: Read + Seek>(
    r: &mut R,
    mdia_kids: &[BoxHdr],
    len: u64,
    steps: &mut usize,
) -> Option<String> {
    let minf = mdia_kids.iter().find(|k| &k.kind == b"minf")?;
    let minf_kids = children(r, minf.content(), minf.end(), len, steps, 16);
    let stbl = minf_kids.iter().find(|k| &k.kind == b"stbl")?;
    let stbl_kids = children(r, stbl.content(), stbl.end(), len, steps, 32);
    let stsd = stbl_kids.iter().find(|k| &k.kind == b"stsd")?;
    let entry = box_header(r, stsd.content() + 8, stsd.end(), len)?;
    if entry.end() > stsd.end() {
        return None;
    }
    match &entry.kind {
        b"ac-3" => Some("ac-3".into()),
        b"ec-3" => Some("ec-3".into()),
        b"Opus" => Some("Opus".into()),
        b"fLaC" => Some("fLaC".into()),
        b"mp4a" => {
            let ver_bytes = read_at(r, entry.content().checked_add(8)?, 2, entry.end().min(len))?;
            let ver = u16::from_be_bytes([ver_bytes[0], ver_bytes[1]]);
            let skip = match ver {
                0 => 28u64,
                1 => 44u64,
                2 => 72u64,
                _ => return None,
            };
            let first = entry.content().checked_add(skip)?;
            if first > entry.end() {
                return None;
            }
            let kids = children(r, first, entry.end(), len, steps, 16);
            if let Some(esds) = kids.iter().find(|k| &k.kind == b"esds") {
                let data = read_small_box(r, esds, len)?;
                return esds_codec_string(&data);
            }
            // QuickTime MOV stores `esds` inside a `wave` box.
            let wave = kids.iter().find(|k| &k.kind == b"wave")?;
            let wave_kids = children(r, wave.content(), wave.end(), len, steps, 16);
            let esds = wave_kids.iter().find(|k| &k.kind == b"esds")?;
            let data = read_small_box(r, esds, len)?;
            esds_codec_string(&data)
        }
        _ => None,
    }
}

fn parse_tkhd<R: Read + Seek>(
    r: &mut R,
    tkhd: &BoxHdr,
    len: u64,
) -> Option<(bool, u32, Option<u64>)> {
    let pos = tkhd.content();
    let end = tkhd.end().min(len);
    let head = read_at(r, pos, 4, end)?;
    let version = head[0];
    let enabled = (head[3] & 1) != 0;
    match version {
        0 => {
            let data = read_at(r, pos + 12, 12, end)?;
            let id = be32(&data, 0)?;
            let dur = be32(&data, 8)?;
            let dur = (dur != 0 && dur != u32::MAX).then_some(u64::from(dur));
            Some((enabled, id, dur))
        }
        1 => {
            let data = read_at(r, pos + 20, 16, end)?;
            let id = be32(&data, 0)?;
            let dur = u64::from_be_bytes(data[8..16].try_into().ok()?);
            let dur = (dur != 0 && dur != u64::MAX).then_some(dur);
            Some((enabled, id, dur))
        }
        _ => None,
    }
}

fn read_box_payload<R: Read + Seek>(
    r: &mut R,
    box_hdr: &BoxHdr,
    max_bytes: u64,
    len: u64,
) -> Result<Vec<u8>, IndexError> {
    let payload_len = box_hdr
        .end()
        .checked_sub(box_hdr.content())
        .ok_or(IndexError::NoIndex)?;
    if payload_len < 8 || payload_len > max_bytes {
        return Err(IndexError::NoIndex);
    }
    read_at(r, box_hdr.content(), payload_len, len).ok_or(IndexError::NoIndex)
}

fn parse_stts<R: Read + Seek>(
    r: &mut R,
    box_hdr: &BoxHdr,
    len: u64,
) -> Result<Vec<SttsRun>, IndexError> {
    let data = read_box_payload(r, box_hdr, MAX_INDEX_BOX_BYTES, len)?;
    let count = be32(&data, 4).ok_or(IndexError::NoIndex)? as usize;
    if count > MAX_TABLE_ENTRIES {
        return Err(IndexError::NoIndex);
    }
    let need = 8usize
        .checked_add(count.checked_mul(8).ok_or(IndexError::NoIndex)?)
        .ok_or(IndexError::NoIndex)?;
    if data.len() < need {
        return Err(IndexError::NoIndex);
    }
    let mut runs = Vec::with_capacity(count);
    for chunk in data[8..need].as_chunks::<8>().0 {
        let c = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let d = u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        runs.push(SttsRun { count: c, delta: d });
    }
    Ok(runs)
}

fn parse_ctts<R: Read + Seek>(
    r: &mut R,
    box_hdr: &BoxHdr,
    len: u64,
) -> Result<Vec<CttsRun>, IndexError> {
    let data = read_box_payload(r, box_hdr, MAX_INDEX_BOX_BYTES, len)?;
    if data[0] > 1 {
        return Err(IndexError::NoIndex);
    }
    let count = be32(&data, 4).ok_or(IndexError::NoIndex)? as usize;
    if count > MAX_TABLE_ENTRIES {
        return Err(IndexError::NoIndex);
    }
    let need = 8usize
        .checked_add(count.checked_mul(8).ok_or(IndexError::NoIndex)?)
        .ok_or(IndexError::NoIndex)?;
    if data.len() < need {
        return Err(IndexError::NoIndex);
    }
    let mut runs = Vec::with_capacity(count);
    for chunk in data[8..need].as_chunks::<8>().0 {
        let c = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        // Many writers store negative composition offsets in version 0 `ctts` tables and FFmpeg
        // reads both version 0 and version 1 as signed `i32`.
        let offset = i32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        runs.push(CttsRun { count: c, offset });
    }
    Ok(runs)
}

fn parse_stss<R: Read + Seek>(
    r: &mut R,
    box_hdr: &BoxHdr,
    total_samples: u64,
    len: u64,
) -> Result<Vec<u64>, IndexError> {
    let data = read_box_payload(r, box_hdr, MAX_INDEX_BOX_BYTES, len)?;
    let count = be32(&data, 4).ok_or(IndexError::NoIndex)? as usize;
    if count == 0 || count > MAX_KEYFRAMES {
        return Err(IndexError::NoIndex);
    }
    let need = 8usize
        .checked_add(count.checked_mul(4).ok_or(IndexError::NoIndex)?)
        .ok_or(IndexError::NoIndex)?;
    if data.len() < need {
        return Err(IndexError::NoIndex);
    }
    let mut indices = Vec::with_capacity(count);
    for chunk in data[8..need].as_chunks::<4>().0 {
        let sample_1 = u64::from(u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        if sample_1 == 0 || sample_1 > total_samples {
            return Err(IndexError::NoIndex);
        }
        indices.push(sample_1 - 1);
    }
    indices.sort_unstable();
    indices.dedup();
    Ok(indices)
}

fn parse_elst<R: Read + Seek>(
    r: &mut R,
    box_hdr: &BoxHdr,
    len: u64,
) -> Result<Vec<ElstEntry>, IndexError> {
    let data = read_box_payload(r, box_hdr, MAX_SMALL_BOX_BYTES, len)?;
    let version = data[0];
    let entry_size = match version {
        0 => 12usize,
        1 => 20usize,
        _ => return Err(IndexError::NoIndex),
    };
    let count = be32(&data, 4).ok_or(IndexError::NoIndex)? as usize;
    if count > MAX_ELST_ENTRIES {
        return Err(IndexError::NoIndex);
    }
    let need = 8usize
        .checked_add(count.checked_mul(entry_size).ok_or(IndexError::NoIndex)?)
        .ok_or(IndexError::NoIndex)?;
    if data.len() < need {
        return Err(IndexError::NoIndex);
    }
    let mut out = Vec::with_capacity(count);
    for chunk in data[8..need].chunks_exact(entry_size) {
        let (segment_duration, media_time, rate_off) = if version == 0 {
            let sd = u64::from(u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
            let mt = i64::from(i32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
            (sd, mt, 8)
        } else {
            let sd = u64::from_be_bytes(chunk[0..8].try_into().map_err(|_| IndexError::NoIndex)?);
            let mt = i64::from_be_bytes(chunk[8..16].try_into().map_err(|_| IndexError::NoIndex)?);
            (sd, mt, 16)
        };
        let rate_int = i16::from_be_bytes([chunk[rate_off], chunk[rate_off + 1]]);
        out.push(ElstEntry {
            segment_duration,
            media_time,
            rate_int,
        });
    }
    Ok(out)
}

/// Computes raw presentation times (in `media_timescale`) for each sorted 0-based sample index
/// in `key_indices`, plus the total decoding duration across all `stts` runs.
fn sample_raw_pts(
    key_indices: &[u64],
    stts: &[SttsRun],
    ctts: &[CttsRun],
) -> Result<(Vec<i128>, u128), IndexError> {
    let mut out = Vec::with_capacity(key_indices.len());

    let mut stts_idx = 0usize;
    let mut stts_rem = stts.first().map_or(0u64, |r| u64::from(r.count));
    let mut stts_delta = stts.first().map_or(0u64, |r| u64::from(r.delta));

    let mut ctts_idx = 0usize;
    let mut ctts_rem = ctts.first().map_or(0u64, |r| u64::from(r.count));
    let mut ctts_off = ctts.first().map_or(0i32, |r| r.offset);

    let mut cur_sample = 0u64;
    let mut cur_dts = 0i128;

    for &target in key_indices {
        let mut advance = target.checked_sub(cur_sample).ok_or(IndexError::NoIndex)?;
        while advance > 0 {
            if stts_rem == 0 {
                stts_idx += 1;
                let Some(run) = stts.get(stts_idx) else {
                    return Err(IndexError::NoIndex);
                };
                stts_rem = u64::from(run.count);
                stts_delta = u64::from(run.delta);
                continue;
            }
            let take = advance.min(stts_rem);
            let dt = i128::from(take)
                .checked_mul(i128::from(stts_delta))
                .ok_or(IndexError::NoIndex)?;
            cur_dts = cur_dts.checked_add(dt).ok_or(IndexError::NoIndex)?;
            stts_rem -= take;
            advance -= take;
        }

        let mut c_adv = target.checked_sub(cur_sample).ok_or(IndexError::NoIndex)?;
        while c_adv > 0 && ctts_idx < ctts.len() {
            if ctts_rem == 0 {
                ctts_idx += 1;
                if let Some(run) = ctts.get(ctts_idx) {
                    ctts_rem = u64::from(run.count);
                    ctts_off = run.offset;
                }
                continue;
            }
            let take = c_adv.min(ctts_rem);
            ctts_rem -= take;
            c_adv -= take;
        }
        // Advance into the first non-zero ctts run if `ctts_rem` hit zero right at `target`.
        while ctts_rem == 0 && ctts_idx + 1 < ctts.len() {
            ctts_idx += 1;
            ctts_rem = u64::from(ctts[ctts_idx].count);
            ctts_off = ctts[ctts_idx].offset;
        }
        let cts = if ctts_idx < ctts.len() && ctts_rem > 0 {
            ctts_off
        } else {
            0
        };

        let pts = cur_dts
            .checked_add(i128::from(cts))
            .ok_or(IndexError::NoIndex)?;
        out.push(pts);
        cur_sample = target;
    }

    // Finish summing `stts` for total media duration.
    let mut total_dts = u128::try_from(cur_dts).unwrap_or(0);
    total_dts = total_dts
        .checked_add(u128::from(stts_rem) * u128::from(stts_delta))
        .ok_or(IndexError::NoIndex)?;
    for run in stts.iter().skip(stts_idx + 1) {
        total_dts = total_dts
            .checked_add(u128::from(run.count) * u128::from(run.delta))
            .ok_or(IndexError::NoIndex)?;
    }

    Ok((out, total_dts))
}

fn elst_duration(elst: &[ElstEntry], movie_timescale: u32) -> Option<Duration> {
    if elst.is_empty() || movie_timescale == 0 {
        return None;
    }
    let total: u128 = elst.iter().try_fold(0u128, |acc, e| {
        acc.checked_add(u128::from(e.segment_duration))
    })?;
    (total > 0).then(|| ticks_to_duration(total, movie_timescale))?
}

fn apply_elst(
    raw_pts: &mut [i128],
    elst: &[ElstEntry],
    movie_timescale: u32,
    media_timescale: u32,
    sample_tables: Option<(&[SttsRun], &[CttsRun])>,
) -> Result<Vec<Duration>, IndexError> {
    raw_pts.sort_unstable();
    if elst.is_empty() {
        let mut out = Vec::with_capacity(raw_pts.len());
        for &pts in raw_pts.iter() {
            let clamped = u128::try_from(pts.max(0)).map_err(|_| IndexError::NoIndex)?;
            out.push(ticks_to_duration(clamped, media_timescale).ok_or(IndexError::NoIndex)?);
        }
        return Ok(out);
    }

    let active_edits = elst
        .iter()
        .filter(|e| e.media_time >= 0 && e.rate_int > 0)
        .count();
    let chunk_index = match (sample_tables, active_edits > 1) {
        (Some((stts, ctts)), true) => Some(SampleChunkIndex::build(stts, ctts)?),
        _ => None,
    };
    let mut work_budget = MAX_TABLE_ENTRIES * 2;
    let mut out = Vec::new();
    let mut timeline_movie = 0u128;

    for entry in elst {
        if entry.media_time == -1 {
            timeline_movie = timeline_movie
                .checked_add(u128::from(entry.segment_duration))
                .ok_or(IndexError::NoIndex)?;
            continue;
        }
        if entry.media_time < 0 || entry.rate_int <= 0 {
            continue;
        }

        let edit_start_ns =
            ticks_to_duration(timeline_movie, movie_timescale).ok_or(IndexError::NoIndex)?;
        let media_start = i128::from(entry.media_time);
        let media_end = if entry.segment_duration == 0 {
            i128::MAX
        } else {
            let dur_media = u128::from(entry.segment_duration)
                .checked_mul(u128::from(media_timescale))
                .map(|v| v.div_ceil(u128::from(movie_timescale)))
                .ok_or(IndexError::NoIndex)?;
            media_start
                .checked_add(i128::try_from(dur_media).map_err(|_| IndexError::NoIndex)?)
                .ok_or(IndexError::NoIndex)?
        };

        let lo = raw_pts.partition_point(|&p| p < media_start);
        let hi = raw_pts.partition_point(|&p| p < media_end);
        let slice = &raw_pts[lo..hi];

        if !slice.is_empty() {
            if out
                .len()
                .checked_add(slice.len())
                .is_none_or(|n| n > MAX_KEYFRAMES)
            {
                return Err(IndexError::NoIndex);
            }
            // FFmpeg (`mov_fix_index`) shifts each edit so its earliest kept sample in
            // presentation order starts at `edit_start_ns`, even when `media_time` falls
            // mid-frame or before the first sample's PTS.
            let effective_media_start = if let Some(ref idx) = chunk_index {
                idx.first_kept_sample_pts(media_start, media_end, &mut work_budget)?
                    .unwrap_or(media_start)
            } else if let Some((stts, ctts)) = sample_tables {
                first_kept_sample_pts(stts, ctts, media_start, media_end, &mut work_budget)?
                    .unwrap_or(media_start)
            } else {
                media_start
            };

            for &pts in slice {
                let rel = u128::try_from(
                    pts.checked_sub(effective_media_start)
                        .ok_or(IndexError::NoIndex)?,
                )
                .map_err(|_| IndexError::NoIndex)?;
                let rel_dur = ticks_to_duration(rel, media_timescale).ok_or(IndexError::NoIndex)?;
                out.push(
                    edit_start_ns
                        .checked_add(rel_dur)
                        .ok_or(IndexError::NoIndex)?,
                );
            }
        }

        timeline_movie = timeline_movie
            .checked_add(u128::from(entry.segment_duration))
            .ok_or(IndexError::NoIndex)?;
    }

    if out.is_empty() {
        return Err(IndexError::NoIndex);
    }
    Ok(out)
}

#[derive(Clone, Copy)]
struct SampleChunk {
    first_dts: i128,
    last_dts: i128,
    count: u64,
    delta: i128,
    cts: i128,
}

struct SampleChunkIndex {
    chunks: Vec<SampleChunk>,
    min_cts: i128,
    max_cts: i128,
}

impl SampleChunkIndex {
    fn build(stts: &[SttsRun], ctts: &[CttsRun]) -> Result<Self, IndexError> {
        let mut chunks = Vec::with_capacity(stts.len());
        let (mut min_cts, mut max_cts) = (0i128, 0i128);
        for r in ctts {
            let o = i128::from(r.offset);
            min_cts = min_cts.min(o);
            max_cts = max_cts.max(o);
        }

        walk_sample_chunks(stts, ctts, |first_dts, count, delta, cts| {
            if chunks.len() >= MAX_TABLE_ENTRIES * 2 {
                return Err(IndexError::NoIndex);
            }
            let last_dts = first_dts
                .checked_add(
                    i128::from(count - 1)
                        .checked_mul(delta)
                        .ok_or(IndexError::NoIndex)?,
                )
                .ok_or(IndexError::NoIndex)?;
            chunks.push(SampleChunk {
                first_dts,
                last_dts,
                count,
                delta,
                cts,
            });
            Ok(())
        })?;

        Ok(Self {
            chunks,
            min_cts,
            max_cts,
        })
    }

    fn first_kept_sample_pts(
        &self,
        media_start: i128,
        media_end: i128,
        work_budget: &mut usize,
    ) -> Result<Option<i128>, IndexError> {
        let start_idx = self
            .chunks
            .partition_point(|c| c.last_dts.saturating_add(self.max_cts) < media_start);
        let mut best: Option<i128> = None;

        for c in &self.chunks[start_idx..] {
            if *work_budget == 0 {
                return Err(IndexError::NoIndex);
            }
            *work_budget -= 1;

            if let Some(bp) = best
                && c.first_dts.saturating_add(self.min_cts) >= bp
            {
                break;
            }
            if let Some(cand) =
                chunk_first_pts_in(c.first_dts, c.count, c.delta, c.cts, media_start, media_end)?
            {
                best = Some(best.map_or(cand, |b| b.min(cand)));
            }
        }
        Ok(best)
    }
}

fn walk_sample_chunks(
    stts: &[SttsRun],
    ctts: &[CttsRun],
    mut f: impl FnMut(i128, u64, i128, i128) -> Result<(), IndexError>,
) -> Result<(), IndexError> {
    let mut cur_dts = 0i128;
    let mut stts_idx = 0usize;
    let mut stts_rem = stts.first().map_or(0u64, |r| u64::from(r.count));
    let mut stts_delta = stts.first().map_or(0i128, |r| i128::from(r.delta));
    let mut ctts_idx = 0usize;
    let mut ctts_rem = ctts.first().map_or(0u64, |r| u64::from(r.count));
    let mut ctts_off = ctts.first().map_or(0i128, |r| i128::from(r.offset));

    while stts_idx < stts.len() {
        if stts_rem == 0 {
            stts_idx += 1;
            let Some(run) = stts.get(stts_idx) else {
                break;
            };
            stts_rem = u64::from(run.count);
            stts_delta = i128::from(run.delta);
            continue;
        }
        while ctts_rem == 0 && ctts_idx + 1 < ctts.len() {
            ctts_idx += 1;
            ctts_rem = u64::from(ctts[ctts_idx].count);
            ctts_off = i128::from(ctts[ctts_idx].offset);
        }
        let (chunk_len, cts) = if ctts_idx < ctts.len() && ctts_rem > 0 {
            (stts_rem.min(ctts_rem), ctts_off)
        } else {
            (stts_rem, 0)
        };
        if chunk_len == 0 {
            break;
        }
        f(cur_dts, chunk_len, stts_delta, cts)?;
        cur_dts = cur_dts
            .checked_add(
                i128::from(chunk_len)
                    .checked_mul(stts_delta)
                    .ok_or(IndexError::NoIndex)?,
            )
            .ok_or(IndexError::NoIndex)?;
        stts_rem -= chunk_len;
        if ctts_idx < ctts.len() && ctts_rem > 0 {
            ctts_rem -= chunk_len;
        }
    }
    Ok(())
}

fn chunk_first_pts_in(
    first_dts: i128,
    count: u64,
    delta: i128,
    cts: i128,
    media_start: i128,
    media_end: i128,
) -> Result<Option<i128>, IndexError> {
    let min_pts = first_dts.checked_add(cts).ok_or(IndexError::NoIndex)?;
    let max_pts = min_pts
        .checked_add(
            i128::from(count - 1)
                .checked_mul(delta)
                .ok_or(IndexError::NoIndex)?,
        )
        .ok_or(IndexError::NoIndex)?;
    if max_pts < media_start || min_pts >= media_end {
        return Ok(None);
    }
    let cand = if min_pts >= media_start {
        min_pts
    } else if delta > 0 {
        let need = media_start - min_pts;
        let steps = (need + delta - 1) / delta;
        if steps >= i128::from(count) {
            return Ok(None);
        }
        min_pts
            .checked_add(steps.checked_mul(delta).ok_or(IndexError::NoIndex)?)
            .ok_or(IndexError::NoIndex)?
    } else {
        return Ok(None);
    };
    Ok((cand < media_end).then_some(cand))
}

/// Returns the minimum sample PTS in `[media_start, media_end)` in presentation order so
/// trimmed or B-frame-reordered edits align with FFmpeg's `mov_fix_index`.
fn first_kept_sample_pts(
    stts: &[SttsRun],
    ctts: &[CttsRun],
    media_start: i128,
    media_end: i128,
    work_budget: &mut usize,
) -> Result<Option<i128>, IndexError> {
    let min_cts = ctts
        .iter()
        .map(|r| i128::from(r.offset))
        .min()
        .unwrap_or(0)
        .min(0);
    let mut best: Option<i128> = None;
    let mut stop = false;

    walk_sample_chunks(stts, ctts, |first_dts, count, delta, cts| {
        if stop {
            return Ok(());
        }
        if *work_budget == 0 {
            return Err(IndexError::NoIndex);
        }
        *work_budget -= 1;

        if let Some(bp) = best
            && first_dts.saturating_add(min_cts) >= bp
        {
            stop = true;
            return Ok(());
        }
        if let Some(cand) =
            chunk_first_pts_in(first_dts, count, delta, cts, media_start, media_end)?
        {
            best = Some(best.map_or(cand, |b| b.min(cand)));
        }
        Ok(())
    })?;

    Ok(best)
}

#[allow(clippy::too_many_arguments)]
fn read_fragmented<R: Read + Seek>(
    r: &mut R,
    len: u64,
    top: &TopLevelBoxes,
    track: &VideoTrackBoxes,
    movie_timescale: u32,
    movie_dur: Option<Duration>,
    elst: &[ElstEntry],
    audio_codecs: Vec<Option<String>>,
) -> Result<KeyframeIndex, IndexError> {
    if let Some(res) = try_mfra(
        r,
        len,
        track,
        movie_timescale,
        movie_dur,
        elst,
        &audio_codecs,
    )? {
        return Ok(res);
    }
    if top.sidx_count == 1
        && let Some(sidx) = top.first_sidx
        && let Some(res) = try_sidx(
            r,
            len,
            &sidx,
            track,
            movie_timescale,
            movie_dur,
            elst,
            &audio_codecs,
        )?
    {
        return Ok(res);
    }
    Err(IndexError::NoIndex)
}

fn try_mfra<R: Read + Seek>(
    r: &mut R,
    len: u64,
    track: &VideoTrackBoxes,
    movie_timescale: u32,
    movie_dur: Option<Duration>,
    elst: &[ElstEntry],
    audio_codecs: &[Option<String>],
) -> Result<Option<KeyframeIndex>, IndexError> {
    if len < 16 {
        return Ok(None);
    }
    let Some(tail) = read_at(r, len - 16, 16, len) else {
        return Ok(None);
    };
    if &tail[4..8] != b"mfro" {
        return Ok(None);
    }
    let mfra_size = u64::from(be32(&tail, 12).ok_or(IndexError::NoIndex)?);
    if !(16..=MAX_INDEX_BOX_BYTES).contains(&mfra_size) || mfra_size > len {
        return Ok(None);
    }
    let mfra_pos = len - mfra_size;
    let Some(mfra) = box_header(r, mfra_pos, len, len) else {
        return Ok(None);
    };
    if &mfra.kind != b"mfra" || mfra.end() != len {
        return Ok(None);
    }
    let kids = children(r, mfra.content(), mfra.end(), len, &mut 0, 64);
    for kid in kids.iter().filter(|k| &k.kind == b"tfra") {
        let data = read_box_payload(r, kid, MAX_INDEX_BOX_BYTES, len)?;
        if data.len() < 16 {
            continue;
        }
        let version = data[0];
        if version > 1 {
            continue;
        }
        let tid = be32(&data, 4).ok_or(IndexError::NoIndex)?;
        if tid != track.track_id {
            continue;
        }
        let lengths = be32(&data, 8).ok_or(IndexError::NoIndex)?;
        let traf_len = (((lengths >> 4) & 3) + 1) as usize;
        let trun_len = (((lengths >> 2) & 3) + 1) as usize;
        let sample_len = ((lengths & 3) + 1) as usize;
        let count = be32(&data, 12).ok_or(IndexError::NoIndex)? as usize;
        if count == 0 || count > MAX_KEYFRAMES {
            return Ok(None);
        }
        let time_len = if version == 1 { 8usize } else { 4usize };
        let entry_size = time_len * 2 + traf_len + trun_len + sample_len;
        let need = 16usize
            .checked_add(count.checked_mul(entry_size).ok_or(IndexError::NoIndex)?)
            .ok_or(IndexError::NoIndex)?;
        if data.len() < need {
            return Ok(None);
        }

        let mut raw_pts = Vec::with_capacity(count);
        for chunk in data[16..need].chunks_exact(entry_size) {
            let t = if version == 1 {
                u64::from_be_bytes(chunk[0..8].try_into().map_err(|_| IndexError::NoIndex)?)
            } else {
                u64::from(u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
            };
            raw_pts.push(i128::from(t));
        }

        let keyframes = apply_elst(
            &mut raw_pts,
            elst,
            movie_timescale,
            track.media_timescale,
            None,
        )?;
        let dur = movie_dur
            .or_else(|| elst_duration(elst, movie_timescale))
            .or_else(|| {
                track
                    .mdhd_duration
                    .and_then(|d| ticks_to_duration(u128::from(d), track.media_timescale))
            });
        return Ok(Some(finish_keyframes(
            keyframes,
            dur,
            track.video_codec.clone(),
            audio_codecs.to_vec(),
        )?));
    }
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
fn try_sidx<R: Read + Seek>(
    r: &mut R,
    len: u64,
    sidx: &BoxHdr,
    track: &VideoTrackBoxes,
    movie_timescale: u32,
    movie_dur: Option<Duration>,
    elst: &[ElstEntry],
    audio_codecs: &[Option<String>],
) -> Result<Option<KeyframeIndex>, IndexError> {
    let payload_len = sidx
        .end()
        .checked_sub(sidx.content())
        .ok_or(IndexError::NoIndex)?;
    if !(24..=MAX_SMALL_BOX_BYTES).contains(&payload_len) {
        return Ok(None);
    }
    let data = read_at(r, sidx.content(), payload_len, len).ok_or(IndexError::NoIndex)?;
    let version = data[0];
    if version > 1 {
        return Ok(None);
    }
    let ref_id = be32(&data, 4).ok_or(IndexError::NoIndex)?;
    if ref_id != track.track_id {
        return Ok(None);
    }
    let timescale = be32(&data, 8).ok_or(IndexError::NoIndex)?;
    if timescale == 0 {
        return Ok(None);
    }
    let (earliest, entries_off) = if version == 0 {
        (
            u64::from(be32(&data, 12).ok_or(IndexError::NoIndex)?),
            24usize,
        )
    } else {
        let e = u64::from_be_bytes(
            data.get(12..20)
                .ok_or(IndexError::NoIndex)?
                .try_into()
                .map_err(|_| IndexError::NoIndex)?,
        );
        (e, 32usize)
    };
    let count_off = entries_off - 2;
    let count = u16::from_be_bytes([
        *data.get(count_off).ok_or(IndexError::NoIndex)?,
        *data.get(count_off + 1).ok_or(IndexError::NoIndex)?,
    ]) as usize;
    if count == 0 || count > MAX_KEYFRAMES {
        return Ok(None);
    }
    let need = entries_off
        .checked_add(count.checked_mul(12).ok_or(IndexError::NoIndex)?)
        .ok_or(IndexError::NoIndex)?;
    if data.len() < need {
        return Ok(None);
    }

    let mut raw_pts = Vec::with_capacity(count);
    let mut t = u128::from(earliest);
    let mut total_sidx_ticks = 0u128;

    for chunk in data[entries_off..need].as_chunks::<12>().0 {
        let w0 = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let sub_dur = u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        let w2 = u32::from_be_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]);
        // Only handle simple flat segment indexes (not hierarchical sub-sidx trees).
        if (w0 >> 31) != 0 {
            return Ok(None);
        }
        let starts_with_sap = (w2 >> 31) != 0;
        let sap_type = (w2 >> 28) & 0x7;
        let sap_delta = w2 & 0x0FFF_FFFF;
        if starts_with_sap && (1..=3).contains(&sap_type) {
            let kf_ticks = t
                .checked_add(u128::from(sap_delta))
                .ok_or(IndexError::NoIndex)?;
            raw_pts.push(i128::try_from(kf_ticks).map_err(|_| IndexError::NoIndex)?);
        }
        t = t
            .checked_add(u128::from(sub_dur))
            .ok_or(IndexError::NoIndex)?;
        total_sidx_ticks = total_sidx_ticks
            .checked_add(u128::from(sub_dur))
            .ok_or(IndexError::NoIndex)?;
    }

    if raw_pts.is_empty() {
        return Ok(None);
    }
    let sidx_dur = ticks_to_duration(total_sidx_ticks, timescale);
    // Reject partial per-fragment `sidx` boxes when the file declares a much longer duration.
    if let (Some(declared), Some(indexed)) = (movie_dur, sidx_dur)
        && indexed < declared / 2
    {
        return Ok(None);
    }

    let keyframes = if elst.is_empty() {
        apply_elst(&mut raw_pts, elst, movie_timescale, timescale, None)?
    } else {
        // `elst.media_time` is in `track.media_timescale`, whereas `sidx` timestamps use
        // `timescale`. Rescale into the track timescale before applying edits.
        if timescale != track.media_timescale {
            let num = i128::from(track.media_timescale);
            let den = i128::from(timescale);
            for pts in &mut raw_pts {
                *pts = pts
                    .checked_mul(num)
                    .and_then(|v| v.checked_add(den / 2))
                    .map(|v| v / den)
                    .ok_or(IndexError::NoIndex)?;
            }
        }
        apply_elst(
            &mut raw_pts,
            elst,
            movie_timescale,
            track.media_timescale,
            None,
        )?
    };
    let dur = movie_dur.or(sidx_dur);
    Ok(Some(finish_keyframes(
        keyframes,
        dur,
        track.video_codec.clone(),
        audio_codecs.to_vec(),
    )?))
}
