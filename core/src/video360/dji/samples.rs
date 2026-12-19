//! MP4 sample tables of the data tracks.

use super::*;

/// The boxes of the sample table of a data track.
struct SampleTable {
    stsc: BoxHdr,
    stsz: BoxHdr,
    stco: BoxHdr,
    wide: bool,
}

/// The sample table of `trak` when its sample entry is `djmd`.
fn djmd_table<R: Read + Seek>(
    r: &mut R,
    trak: &BoxHdr,
    len: u64,
    steps: &mut usize,
) -> Option<SampleTable> {
    let kids = children(r, trak.content(), trak.end(), len, steps, 32);
    let mdia = kids.iter().find(|k| &k.kind == b"mdia")?;
    let kids = children(r, mdia.content(), mdia.end(), len, steps, 16);
    let minf = kids.iter().find(|k| &k.kind == b"minf")?;
    let kids = children(r, minf.content(), minf.end(), len, steps, 16);
    let stbl = kids.iter().find(|k| &k.kind == b"stbl")?;
    let kids = children(r, stbl.content(), stbl.end(), len, steps, 32);
    let stsd = kids.iter().find(|k| &k.kind == b"stsd")?;
    // full box (4) + entry count (4), then the first sample entry.
    let entry = box_header(r, stsd.content() + 8, stsd.end(), len)?;
    if &entry.kind != b"djmd" {
        return None;
    }
    let find = |kind: &[u8; 4]| kids.iter().find(|k| &k.kind == kind).copied();
    let (stco, wide) = match find(b"stco") {
        Some(b) => (b, false),
        None => (find(b"co64")?, true),
    };
    Some(SampleTable {
        stsc: find(b"stsc")?,
        stsz: find(b"stsz")?,
        stco,
        wide,
    })
}

/// Where the first `max` samples of a track are: `(file offset, size)`.
fn sample_locations<R: Read + Seek>(
    r: &mut R,
    t: &SampleTable,
    len: u64,
    max: usize,
) -> Option<Vec<(u64, u32)>> {
    // stsz: version/flags, uniform sample size, count, then one u32 per sample when not uniform.
    let head = read_at(r, t.stsz.content(), 12, len)?;
    let (uniform, count) = (be32(&head, 4)?, be32(&head, 8)? as usize);
    let n = count.min(max);
    let content = t.stsz.size.saturating_sub(t.stsz.hdr);
    let sizes: Vec<u32> = if uniform != 0 {
        vec![uniform; n]
    } else {
        if 12 + 4 * n as u64 > content {
            return None;
        }
        let b = read_at(r, t.stsz.content() + 12, 4 * n as u64, len)?;
        b.as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_be_bytes(*c))
            .collect()
    };

    // stsc: version/flags, count, then (first chunk, samples per chunk, description) per entry.
    let head = read_at(r, t.stsc.content(), 8, len)?;
    let entries = u64::from(be32(&head, 4)?)
        .min(MAX_STSC)
        .min(t.stsc.size.saturating_sub(t.stsc.hdr + 8) / 12);
    let b = read_at(r, t.stsc.content() + 8, 12 * entries, len)?;
    let runs: Vec<(u32, u32)> = b
        .as_chunks::<12>()
        .0
        .iter()
        .filter_map(|c| Some((be32(c, 0)?, be32(c, 4)?)))
        .collect();

    // stco / co64: version/flags, count, then one offset per chunk. A chunk holds at least one
    // sample, so `n` chunks are enough.
    let head = read_at(r, t.stco.content(), 8, len)?;
    let width = if t.wide { 8 } else { 4 };
    let chunks = (u64::from(be32(&head, 4)?))
        .min(n as u64)
        .min(t.stco.size.saturating_sub(t.stco.hdr + 8) / width);
    let b = read_at(r, t.stco.content() + 8, chunks * width, len)?;
    let offsets: Vec<u64> = if t.wide {
        b.as_chunks::<8>()
            .0
            .iter()
            .map(|c| u64::from_be_bytes(*c))
            .collect()
    } else {
        b.as_chunks::<4>()
            .0
            .iter()
            .map(|c| u64::from(u32::from_be_bytes(*c)))
            .collect()
    };

    let mut out = Vec::with_capacity(n);
    let mut run = 0usize;
    for (i, &base) in offsets.iter().enumerate() {
        let chunk = i as u32 + 1;
        while runs.get(run + 1).is_some_and(|next| next.0 <= chunk) {
            run += 1;
        }
        let per_chunk = runs.get(run).map_or(0, |r| r.1);
        let mut at = base;
        for _ in 0..per_chunk {
            let Some(&size) = sizes.get(out.len()) else {
                return Some(out);
            };
            out.push((at, size));
            at = at.checked_add(u64::from(size))?;
        }
    }
    Some(out)
}

/// The first `max` samples of the first `djmd` track.
pub(super) fn read_samples<R: Read + Seek>(
    r: &mut R,
    len: u64,
    max: usize,
) -> Option<Vec<Vec<u8>>> {
    let mut steps = 0usize;
    let moov = find_moov(r, len, &mut steps)?;
    let traks = children(r, moov.content(), moov.end(), len, &mut steps, 64);
    let table = traks
        .iter()
        .filter(|k| &k.kind == b"trak")
        .find_map(|k| djmd_table(r, k, len, &mut steps))?;
    let places = sample_locations(r, &table, len, max)?;
    if places.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(places.len());
    for (at, size) in places {
        // An unreadable or absurd sample is an empty one: the frame numbers stay in step.
        let sample = if u64::from(size) <= MAX_SAMPLE {
            read_at(r, at, u64::from(size), len)
        } else {
            None
        };
        out.push(sample.unwrap_or_default());
    }
    Some(out)
}
