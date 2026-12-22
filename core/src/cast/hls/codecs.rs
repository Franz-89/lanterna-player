//! Derives RFC 6381 codec strings from real container codec configuration boxes (`avcC`, `hvcC`,
//! `esds`, Matroska `CodecPrivate`) without guessing profiles or levels.

use std::fmt::Write as _;

/// Builds an RFC 6381 H.264 codec string (`avc1.PPCCLL`) from an `AVCDecoderConfigurationRecord`.
pub(super) fn avcc_codec_string(prefix: &str, data: &[u8]) -> Option<String> {
    if data.len() < 4 || data[0] != 1 {
        return None;
    }
    let (profile, compat, level) = (data[1], data[2], data[3]);
    if profile == 0 || level == 0 {
        return None;
    }
    Some(format!("{prefix}.{profile:02X}{compat:02X}{level:02X}"))
}

/// Builds an RFC 6381 HEVC codec string (`hvc1.<profile>.<compat>.<tier><level>.<constraints>`)
/// from an `HEVCDecoderConfigurationRecord` per ISO/IEC 14496-15 Annex E.3.
pub(super) fn hvcc_codec_string(prefix: &str, data: &[u8]) -> Option<String> {
    if data.len() < 23 || data[0] != 1 {
        return None;
    }
    let b1 = data[1];
    let space = match (b1 >> 6) & 0x03 {
        1 => "A",
        2 => "B",
        3 => "C",
        _ => "",
    };
    let tier = if (b1 >> 5) & 0x01 != 0 { 'H' } else { 'L' };
    let profile_idc = b1 & 0x1F;
    let level_idc = data[12];
    if profile_idc == 0 || level_idc == 0 {
        return None;
    }
    let compat = u32::from_be_bytes([data[2], data[3], data[4], data[5]]).reverse_bits();

    let mut out = format!("{prefix}.{space}{profile_idc}.{compat:X}.{tier}{level_idc}");
    let constraints = &data[6..12];
    let mut end = constraints.len();
    while end > 0 && constraints[end - 1] == 0 {
        end -= 1;
    }
    for &b in &constraints[..end] {
        let _ = write!(out, ".{b:X}");
    }
    Some(out)
}

/// Builds an RFC 6381 MPEG-4 Audio codec string (`mp4a.40.<aot>`) from an `AudioSpecificConfig`.
pub(super) fn aac_codec_string_from_asc(asc: &[u8]) -> Option<String> {
    if asc.len() < 2 {
        return None;
    }
    let aot_5 = asc[0] >> 3;
    let aot = if aot_5 == 31 {
        32 + (((asc[0] & 0x07) << 3) | (asc[1] >> 5))
    } else {
        aot_5
    };
    (aot > 0).then(|| format!("mp4a.40.{aot}"))
}

/// Extracts an RFC 6381 audio codec string from an MP4 `esds` box payload (starting with the
/// 4-byte FullBox version/flags).
pub(super) fn esds_codec_string(data: &[u8]) -> Option<String> {
    let mut body = data.get(4..)?;
    // Walk to tag 0x03 (ES_DescrTag).
    let (es_tag, es_payload, _) = read_descriptor(body)?;
    if es_tag != 0x03 || es_payload.len() < 3 {
        return None;
    }
    let flags = es_payload[2];
    let mut off = 3usize;
    if (flags & 0x80) != 0 {
        off = off.checked_add(2)?;
    }
    if (flags & 0x40) != 0 {
        let url_len = usize::from(*es_payload.get(off)?);
        off = off.checked_add(1 + url_len)?;
    }
    if (flags & 0x20) != 0 {
        off = off.checked_add(2)?;
    }
    body = es_payload.get(off..)?;

    while !body.is_empty() {
        let (tag, payload, next) = read_descriptor(body)?;
        body = &body[next..];
        if tag != 0x04 {
            continue;
        }
        if payload.len() < 13 {
            return None;
        }
        let oti = payload[0];
        match oti {
            0x40 => {
                let mut sub = &payload[13..];
                while !sub.is_empty() {
                    let (stag, spayload, snext) = read_descriptor(sub)?;
                    sub = &sub[snext..];
                    if stag == 0x05 {
                        return aac_codec_string_from_asc(spayload);
                    }
                }
                return None;
            }
            0x6B => return Some("mp4a.40.34".into()),
            0x69 => return Some("mp4a.40.33".into()),
            0x66 => return Some("mp4a.66".into()),
            0x67 => return Some("mp4a.67".into()),
            0x68 => return Some("mp4a.68".into()),
            _ => return None,
        }
    }
    None
}

fn read_descriptor(buf: &[u8]) -> Option<(u8, &[u8], usize)> {
    let tag = *buf.first()?;
    let mut pos = 1usize;
    let mut size = 0usize;
    for _ in 0..4 {
        let b = *buf.get(pos)?;
        pos += 1;
        size = (size << 7) | usize::from(b & 0x7F);
        if (b & 0x80) == 0 {
            let end = pos.checked_add(size)?;
            let payload = buf.get(pos..end)?;
            return Some((tag, payload, end));
        }
    }
    None
}
