//! The tables of a track of MP4 or MOV: when its samples are shown, and its edit list.

use std::io::{Read, Seek};

use super::BoxHdr;
use crate::common::binary::bytes::be32;
use crate::common::binary::read_at;

/// Largest table of samples that is read.
pub(crate) const MAX_TABLE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_ELST_BYTES: u64 = 1024 * 1024;
pub(crate) const MAX_TABLE_ENTRIES: usize = 2_000_000;
const MAX_ELST_ENTRIES: usize = 4096;

#[derive(Clone, Copy)]
pub(crate) struct SttsRun {
    pub(crate) count: u32,
    pub(crate) delta: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct CttsRun {
    pub(crate) count: u32,
    pub(crate) offset: i32,
}

#[derive(Clone, Copy)]
pub(crate) struct ElstEntry {
    pub(crate) segment_duration: u64,
    pub(crate) media_time: i64,
    pub(crate) rate_int: i16,
}

/// The time scale of an `mvhd` or `mdhd` box, and its duration when it says one.
pub(crate) fn parse_mvhd<R: Read + Seek>(
    r: &mut R,
    mvhd: &BoxHdr,
    len: u64,
) -> Option<(u32, Option<u64>)> {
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

/// The content of a box of 8 to `max_bytes` bytes.
pub(crate) fn read_box_payload<R: Read + Seek>(
    r: &mut R,
    box_hdr: &BoxHdr,
    max_bytes: u64,
    len: u64,
) -> Option<Vec<u8>> {
    let payload_len = box_hdr.end().checked_sub(box_hdr.content())?;
    if payload_len < 8 || payload_len > max_bytes {
        return None;
    }
    read_at(r, box_hdr.content(), payload_len, len)
}

/// The time to decode of each run of samples.
pub(crate) fn parse_stts<R: Read + Seek>(
    r: &mut R,
    box_hdr: &BoxHdr,
    len: u64,
) -> Option<Vec<SttsRun>> {
    let data = read_box_payload(r, box_hdr, MAX_TABLE_BYTES, len)?;
    let count = be32(&data, 4)? as usize;
    if count > MAX_TABLE_ENTRIES {
        return None;
    }
    let need = 8usize.checked_add(count.checked_mul(8)?)?;
    if data.len() < need {
        return None;
    }
    let mut runs = Vec::with_capacity(count);
    for chunk in data[8..need].as_chunks::<8>().0 {
        let c = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let d = u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        runs.push(SttsRun { count: c, delta: d });
    }
    Some(runs)
}

/// How much later than it is decoded each run of samples is shown.
pub(crate) fn parse_ctts<R: Read + Seek>(
    r: &mut R,
    box_hdr: &BoxHdr,
    len: u64,
) -> Option<Vec<CttsRun>> {
    let data = read_box_payload(r, box_hdr, MAX_TABLE_BYTES, len)?;
    if data[0] > 1 {
        return None;
    }
    let count = be32(&data, 4)? as usize;
    if count > MAX_TABLE_ENTRIES {
        return None;
    }
    let need = 8usize.checked_add(count.checked_mul(8)?)?;
    if data.len() < need {
        return None;
    }
    let mut runs = Vec::with_capacity(count);
    for chunk in data[8..need].as_chunks::<8>().0 {
        let c = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        // Many writers store negative composition offsets in version 0 `ctts` tables and FFmpeg
        // reads both version 0 and version 1 as signed `i32`.
        let offset = i32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        runs.push(CttsRun { count: c, offset });
    }
    Some(runs)
}

pub(crate) fn parse_elst<R: Read + Seek>(
    r: &mut R,
    box_hdr: &BoxHdr,
    len: u64,
) -> Option<Vec<ElstEntry>> {
    let data = read_box_payload(r, box_hdr, MAX_ELST_BYTES, len)?;
    let version = data[0];
    let entry_size = match version {
        0 => 12usize,
        1 => 20usize,
        _ => return None,
    };
    let count = be32(&data, 4)? as usize;
    if count > MAX_ELST_ENTRIES {
        return None;
    }
    let need = 8usize.checked_add(count.checked_mul(entry_size)?)?;
    if data.len() < need {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for chunk in data[8..need].chunks_exact(entry_size) {
        let (segment_duration, media_time, rate_off) = if version == 0 {
            let sd = u64::from(u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
            let mt = i64::from(i32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
            (sd, mt, 8)
        } else {
            let sd = u64::from_be_bytes(chunk[0..8].try_into().ok()?);
            let mt = i64::from_be_bytes(chunk[8..16].try_into().ok()?);
            (sd, mt, 16)
        };
        let rate_int = i16::from_be_bytes([chunk[rate_off], chunk[rate_off + 1]]);
        out.push(ElstEntry {
            segment_duration,
            media_time,
            rate_int,
        });
    }
    Some(out)
}

/// Computes raw presentation times (in `media_timescale`) for each sorted 0-based sample index
/// in `key_indices`, plus the total decoding duration across all `stts` runs.
pub(crate) fn sample_raw_pts(
    key_indices: &[u64],
    stts: &[SttsRun],
    ctts: &[CttsRun],
) -> Option<(Vec<i128>, u128)> {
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
        let mut advance = target.checked_sub(cur_sample)?;
        while advance > 0 {
            if stts_rem == 0 {
                stts_idx += 1;
                let run = stts.get(stts_idx)?;
                stts_rem = u64::from(run.count);
                stts_delta = u64::from(run.delta);
                continue;
            }
            let take = advance.min(stts_rem);
            let dt = i128::from(take).checked_mul(i128::from(stts_delta))?;
            cur_dts = cur_dts.checked_add(dt)?;
            stts_rem -= take;
            advance -= take;
        }

        let mut c_adv = target.checked_sub(cur_sample)?;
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

        let pts = cur_dts.checked_add(i128::from(cts))?;
        out.push(pts);
        cur_sample = target;
    }

    // Finish summing `stts` for total media duration.
    let mut total_dts = u128::try_from(cur_dts).unwrap_or(0);
    total_dts = total_dts.checked_add(u128::from(stts_rem) * u128::from(stts_delta))?;
    for run in stts.iter().skip(stts_idx + 1) {
        total_dts = total_dts.checked_add(u128::from(run.count) * u128::from(run.delta))?;
    }

    Some((out, total_dts))
}
