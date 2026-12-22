use std::collections::HashSet;
use std::io::{Read, Seek};
use std::time::Duration;

use crate::common::binary::bmff::MAX_STEPS;
use crate::common::binary::ebml::{
    ID_CLUSTER, ID_CODEC_ID, ID_CODEC_PRIVATE, ID_CUE_POINT, ID_CUE_TIME, ID_CUE_TRACK,
    ID_CUE_TRACK_POSITIONS, ID_CUES, ID_DURATION, ID_FLAG_ENABLED, ID_INFO, ID_SEEKHEAD,
    ID_TIMESTAMP_SCALE, ID_TRACK_ENTRY, ID_TRACK_NUMBER, ID_TRACK_TYPE, ID_TRACKS, ebml_at,
    ebml_iter, find_segment, float, seek_head_entries, uint,
};
use crate::common::binary::read_at;

use super::codecs::{aac_codec_string_from_asc, avcc_codec_string, hvcc_codec_string};
use super::keyframes::{
    IndexError, KeyframeIndex, MAX_INDEX_BOX_BYTES, MAX_KEYFRAMES, MAX_SMALL_BOX_BYTES,
    finish_keyframes,
};

const MAX_SEEKHEAD_BYTES: u64 = 256 * 1024;
const MAX_TRACKS_BYTES: u64 = 1024 * 1024;
const MAX_SECONDARY_SEEKHEADS: usize = 4;

pub(super) fn read_matroska_keyframes<R: Read + Seek>(
    r: &mut R,
    len: u64,
) -> Result<KeyframeIndex, IndexError> {
    let (seg_data, seg_end, seg_size) = find_segment(r, len).ok_or(IndexError::NoIndex)?;
    // Streaming/unfinalized segments without a known size have no reliable index.
    if seg_size.is_none() {
        return Err(IndexError::NoIndex);
    }

    let mut pos = seg_data;
    let mut info_body: Option<Vec<u8>> = None;
    let mut tracks_body: Option<Vec<u8>> = None;
    let mut cues_body: Option<Vec<u8>> = None;
    let mut seeks: Vec<(u32, u64)> = Vec::new();

    for _ in 0..MAX_STEPS {
        if pos >= seg_end {
            break;
        }
        let Some(e) = ebml_at(r, pos, seg_end) else {
            break;
        };
        if e.id == ID_CLUSTER {
            // Never scan clusters: anything after the first cluster must be reached via SeekHead.
            break;
        }
        let size = e.size.ok_or(IndexError::NoIndex)?;
        let content = pos.checked_add(e.hdr).ok_or(IndexError::NoIndex)?;
        let next = content.checked_add(size).ok_or(IndexError::NoIndex)?;
        if next > seg_end {
            return Err(IndexError::NoIndex);
        }
        match e.id {
            ID_SEEKHEAD if size <= MAX_SEEKHEAD_BYTES => {
                let body = read_at(r, content, size, len).ok_or(IndexError::NoIndex)?;
                seeks.extend(seek_head_entries(&body));
            }
            ID_INFO if info_body.is_none() && size <= MAX_SMALL_BOX_BYTES => {
                info_body = Some(read_at(r, content, size, len).ok_or(IndexError::NoIndex)?);
            }
            ID_TRACKS if tracks_body.is_none() && size <= MAX_TRACKS_BYTES => {
                tracks_body = Some(read_at(r, content, size, len).ok_or(IndexError::NoIndex)?);
            }
            ID_CUES if cues_body.is_none() && size <= MAX_INDEX_BOX_BYTES => {
                cues_body = Some(read_at(r, content, size, len).ok_or(IndexError::NoIndex)?);
            }
            _ => {}
        }
        pos = next;
    }

    // Follow up to a few secondary SeekHeads (e.g. a front SeekHead pointing to a tail SeekHead).
    if cues_body.is_none() && !seeks.iter().any(|(id, _)| *id == ID_CUES) {
        let mut visited = HashSet::new();
        let mut extra_seeks = Vec::new();
        for &(id, rel) in &seeks {
            if id != ID_SEEKHEAD || visited.len() >= MAX_SECONDARY_SEEKHEADS || !visited.insert(rel)
            {
                continue;
            }
            if let Some(body) = read_seek_target(
                r,
                seg_data,
                seg_end,
                len,
                rel,
                ID_SEEKHEAD,
                MAX_SEEKHEAD_BYTES,
            )? {
                extra_seeks.extend(seek_head_entries(&body));
            }
        }
        seeks.extend(extra_seeks);
    }

    if info_body.is_none()
        && let Some((_, rel)) = seeks.iter().find(|(id, _)| *id == ID_INFO)
    {
        info_body = read_seek_target(
            r,
            seg_data,
            seg_end,
            len,
            *rel,
            ID_INFO,
            MAX_SMALL_BOX_BYTES,
        )?;
    }
    if tracks_body.is_none()
        && let Some((_, rel)) = seeks.iter().find(|(id, _)| *id == ID_TRACKS)
    {
        tracks_body =
            read_seek_target(r, seg_data, seg_end, len, *rel, ID_TRACKS, MAX_TRACKS_BYTES)?;
    }
    if cues_body.is_none()
        && let Some((_, rel)) = seeks.iter().find(|(id, _)| *id == ID_CUES)
    {
        cues_body = read_seek_target(
            r,
            seg_data,
            seg_end,
            len,
            *rel,
            ID_CUES,
            MAX_INDEX_BOX_BYTES,
        )?;
    }

    let cues_body = cues_body.ok_or(IndexError::NoIndex)?;
    let tracks_body = tracks_body.ok_or(IndexError::NoIndex)?;

    let (timestamp_scale, duration) = match info_body.as_deref() {
        Some(body) => parse_info(body)?,
        None => (1_000_000, None),
    };
    let tracks = parse_tracks(&tracks_body).ok_or(IndexError::NoIndex)?;
    let keyframes = parse_cues(&cues_body, tracks.video_track, timestamp_scale)?;

    finish_keyframes(keyframes, duration, tracks.video_codec, tracks.audio_codecs)
}

fn read_seek_target<R: Read + Seek>(
    r: &mut R,
    seg_data: u64,
    seg_end: u64,
    len: u64,
    rel: u64,
    expected_id: u32,
    max_bytes: u64,
) -> Result<Option<Vec<u8>>, IndexError> {
    let Some(abs) = seg_data.checked_add(rel) else {
        return Err(IndexError::NoIndex);
    };
    if abs >= seg_end {
        return Ok(None);
    }
    let Some(e) = ebml_at(r, abs, seg_end) else {
        return Ok(None);
    };
    if e.id != expected_id {
        return Ok(None);
    }
    let size = e.size.ok_or(IndexError::NoIndex)?;
    if size > max_bytes {
        return Err(IndexError::NoIndex);
    }
    let content = abs.checked_add(e.hdr).ok_or(IndexError::NoIndex)?;
    let end = content.checked_add(size).ok_or(IndexError::NoIndex)?;
    if end > seg_end {
        return Err(IndexError::NoIndex);
    }
    Ok(read_at(r, content, size, len))
}

fn parse_info(body: &[u8]) -> Result<(u64, Option<Duration>), IndexError> {
    let mut scale = 1_000_000u64;
    let mut raw_duration = None;
    for (id, v) in ebml_iter(body).take(256) {
        match id {
            ID_TIMESTAMP_SCALE if (1..=8).contains(&v.len()) => scale = uint(v),
            ID_DURATION => raw_duration = float(v),
            _ => {}
        }
    }
    if scale == 0 {
        return Err(IndexError::NoIndex);
    }
    let duration = raw_duration.and_then(|d| {
        if !d.is_finite() || d <= 0.0 {
            return None;
        }
        let ns = d * (scale as f64);
        if !ns.is_finite() || ns <= 0.0 || ns > (u64::MAX as f64) {
            return None;
        }
        Some(Duration::from_nanos(ns.round() as u64))
    });
    Ok((scale, duration))
}

struct ParsedTracks {
    video_track: u64,
    video_codec: Option<String>,
    audio_codecs: Vec<Option<String>>,
}

fn parse_tracks(body: &[u8]) -> Option<ParsedTracks> {
    let mut video_track = None;
    let mut video_codec = None;
    let mut fallback_track = None;
    let mut fallback_codec = None;
    let mut audio_codecs = Vec::new();

    for (id, entry) in ebml_iter(body).take(256) {
        if id != ID_TRACK_ENTRY {
            continue;
        }
        let mut track_type = None;
        let mut track_num = None;
        let mut enabled = true;
        let mut codec_id: Option<&[u8]> = None;
        let mut codec_private: &[u8] = &[];
        for (id, v) in ebml_iter(entry).take(64) {
            match id {
                ID_TRACK_TYPE => track_type = Some(uint(v)),
                ID_TRACK_NUMBER => track_num = Some(uint(v)),
                ID_FLAG_ENABLED => enabled = uint(v) != 0,
                ID_CODEC_ID => codec_id = Some(v),
                ID_CODEC_PRIVATE => codec_private = v,
                _ => {}
            }
        }
        let codec_id_str = codec_id.and_then(|b| std::str::from_utf8(b).ok());
        if track_type == Some(1)
            && let Some(num) = track_num.filter(|n| *n > 0)
        {
            let vc = codec_id_str.and_then(|c| mkv_video_codec(c, codec_private));
            if enabled && video_track.is_none() {
                video_track = Some(num);
                video_codec = vc;
            } else if fallback_track.is_none() {
                fallback_track = Some(num);
                fallback_codec = vc;
            }
        } else if track_type == Some(2) {
            audio_codecs.push(codec_id_str.and_then(|c| mkv_audio_codec(c, codec_private)));
        }
    }

    let (vt, vc) = match video_track {
        Some(t) => (t, video_codec),
        None => (fallback_track?, fallback_codec),
    };
    Some(ParsedTracks {
        video_track: vt,
        video_codec: vc,
        audio_codecs,
    })
}

fn mkv_video_codec(codec_id: &str, private: &[u8]) -> Option<String> {
    match codec_id {
        "V_MPEG4/ISO/AVC" => avcc_codec_string("avc1", private),
        "V_MPEGH/ISO/HEVC" => hvcc_codec_string("hvc1", private),
        _ => None,
    }
}

fn mkv_audio_codec(codec_id: &str, private: &[u8]) -> Option<String> {
    match codec_id {
        "A_AAC" => aac_codec_string_from_asc(private),
        c if c.starts_with("A_AAC/") => aac_codec_string_from_asc(private),
        "A_AC3" => Some("ac-3".into()),
        "A_EAC3" => Some("ec-3".into()),
        "A_OPUS" => Some("Opus".into()),
        "A_FLAC" => Some("fLaC".into()),
        "A_MPEG/L3" => Some("mp4a.40.34".into()),
        _ => None,
    }
}

pub(super) fn parse_cues(
    body: &[u8],
    video_track: u64,
    timestamp_scale: u64,
) -> Result<Vec<Duration>, IndexError> {
    let mut keyframes = Vec::new();
    for (idx, (id, point)) in ebml_iter(body).enumerate() {
        if idx >= MAX_KEYFRAMES {
            return Err(IndexError::NoIndex);
        }
        if id != ID_CUE_POINT {
            continue;
        }
        let mut cue_time = None;
        let mut matches_video = false;
        for (id, v) in ebml_iter(point).take(64) {
            match id {
                ID_CUE_TIME if (1..=8).contains(&v.len()) => cue_time = Some(uint(v)),
                ID_CUE_TRACK_POSITIONS => {
                    for (pid, pv) in ebml_iter(v).take(32) {
                        if pid == ID_CUE_TRACK && uint(pv) == video_track {
                            matches_video = true;
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
        if matches_video && let Some(ticks) = cue_time {
            let ns = u128::from(ticks)
                .checked_mul(u128::from(timestamp_scale))
                .ok_or(IndexError::NoIndex)?;
            let secs = u64::try_from(ns / 1_000_000_000).map_err(|_| IndexError::NoIndex)?;
            let subsec = (ns % 1_000_000_000) as u32;
            keyframes.push(Duration::new(secs, subsec));
        }
    }
    Ok(keyframes)
}
