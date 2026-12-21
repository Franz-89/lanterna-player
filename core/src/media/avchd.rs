//! AVCHD folder detection and bounded `.MPL` (`MPLS`) playlist parsing.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use crate::library::playlist::natural_cmp;

mod ts;

/// Maximum `.MPL` playlist size we read into memory (1 MiB).
const MAX_MPL_BYTES: usize = 1024 * 1024;
/// Blu-ray / AVCHD MPLS header size up to `PlayList_start_address` and reserved bytes.
const MPLS_HEADER_SIZE: usize = 40;
/// Minimum `PlayItem` body bytes needed to read clip name, codec, and IN/OUT timestamps.
const MIN_PLAY_ITEM_BODY: usize = 20;
/// Maximum PlayItems parsed from one `.MPL` file.
const MAX_PLAY_ITEMS: usize = 10_000;
/// How far (90 kHz ticks, 2 s) a PlayItem's IN and OUT times may be from the clip's first and last
/// video timestamps for the item to count as the whole clip.
const TRIM_TOLERANCE: u64 = 180_000;

/// One clip reference inside an AVCHD `.MPL` playlist.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlayItem {
    pub(crate) clip: String,
    pub(crate) duration_secs: f64,
    /// IN and OUT times on the 45 kHz clock of the clip's own timestamps.
    pub(crate) in_ticks: u32,
    pub(crate) out_ticks: u32,
    /// The item continues the previous one without a gap (`connection_condition` 5 or 6).
    pub(crate) seamless: bool,
}

/// Resolved AVCHD structure: recording-ordered playlist entries and multi-part split recordings.
#[derive(Debug)]
pub(crate) struct AvchdFolder {
    pub(crate) entries: Vec<PathBuf>,
    pub(crate) recordings: Vec<Vec<(PathBuf, f64)>>,
}

fn be_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn be_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Bounded parser for AVCHD `PLAYLIST/*.MPL` (MPLS binary format). Never panics on truncated,
/// oversized, or malformed input.
pub(crate) fn parse_mpl(bytes: &[u8]) -> Option<Vec<PlayItem>> {
    if bytes.len() < MPLS_HEADER_SIZE || bytes.len() > MAX_MPL_BYTES {
        return None;
    }
    if bytes.get(0..4)? != b"MPLS" || !bytes.get(4..8)?.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let playlist_start = be_u32(bytes, 8)? as usize;
    if playlist_start < MPLS_HEADER_SIZE {
        return None;
    }
    let block_len = be_u32(bytes, playlist_start)? as usize;
    if block_len < 6 {
        return None;
    }
    let body_start = playlist_start.checked_add(4)?;
    let block_end = body_start.checked_add(block_len)?;
    if block_end > bytes.len() {
        return None;
    }
    let num_items = usize::from(be_u16(bytes, playlist_start.checked_add(6)?)?);
    if num_items == 0 || num_items > MAX_PLAY_ITEMS {
        return None;
    }

    let mut items = Vec::with_capacity(num_items.min(64));
    let mut cursor = playlist_start.checked_add(10)?;
    for _ in 0..num_items {
        let item_len = usize::from(be_u16(bytes, cursor)?);
        let item_body = cursor.checked_add(2)?;
        let item_end = item_body.checked_add(item_len)?;
        if item_end > block_end || item_len < MIN_PLAY_ITEM_BODY {
            return None;
        }
        let clip_bytes = bytes.get(item_body..item_body + 5)?;
        if !clip_bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
        {
            return None;
        }
        let codec = bytes.get(item_body + 5..item_body + 9)?;
        if !codec.eq_ignore_ascii_case(b"M2TS") {
            return None;
        }
        let in_time = be_u32(bytes, item_body + 12)?;
        let out_time = be_u32(bytes, item_body + 16)?;
        let ticks = out_time.checked_sub(in_time)?;
        if ticks == 0 {
            return None;
        }
        let clip = std::str::from_utf8(clip_bytes).ok()?.to_string();
        // The low nibble of the second flags byte is the connection condition.
        let connection = bytes.get(item_body + 10)? & 0x0F;
        items.push(PlayItem {
            clip,
            duration_secs: f64::from(ticks) / 45_000.0,
            in_ticks: in_time,
            out_ticks: out_time,
            seamless: matches!(connection, 5 | 6),
        });
        cursor = item_end;
    }
    (!items.is_empty()).then_some(items)
}

pub(crate) fn read_mpl(path: &Path) -> Option<Vec<PlayItem>> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > MAX_MPL_BYTES as u64 {
        return None;
    }
    let mut buf = Vec::new();
    file.take(MAX_MPL_BYTES as u64 + 1)
        .read_to_end(&mut buf)
        .ok()?;
    parse_mpl(&buf)
}

fn name_is(path: &Path, expected: &str) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case(expected))
}

fn has_ext(path: &Path, expected: &str) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(expected))
}

fn child_dir(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut matches: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir() && name_is(p, name))
        .collect();
    matches.sort();
    matches.into_iter().next()
}

fn dir_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort_by(|a, b| {
        let an = a
            .file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default();
        let bn = b
            .file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default();
        natural_cmp(&an, &bn).then_with(|| a.cmp(b))
    });
    files
}

/// Checks that `bdmv` is an AVCHD `BDMV` folder and NOT a Blu-ray `BDMV` folder.
/// Blu-ray uses `.m2ts`, `.mpls`, `.clpi`, and `.bdmv`; AVCHD uses `.MTS`, `.MPL`, `.CPI`, `.BDM`.
fn is_avchd_bdmv(bdmv: &Path) -> bool {
    let Some(stream_dir) = child_dir(bdmv, "STREAM") else {
        return false;
    };
    // Reject Blu-ray root metadata files (index.bdmv, MovieObject.bdmv).
    if dir_files(bdmv).iter().any(|p| has_ext(p, "bdmv")) {
        return false;
    }
    let stream_files = dir_files(&stream_dir);
    // Reject Blu-ray streams (.m2ts); require at least one AVCHD .MTS clip.
    if stream_files.iter().any(|p| has_ext(p, "m2ts")) {
        return false;
    }
    if !stream_files.iter().any(|p| has_ext(p, "mts")) {
        return false;
    }
    if let Some(playlist_dir) = child_dir(bdmv, "PLAYLIST")
        && dir_files(&playlist_dir).iter().any(|p| has_ext(p, "mpls"))
    {
        return false;
    }
    if let Some(clipinf_dir) = child_dir(bdmv, "CLIPINF")
        && dir_files(&clipinf_dir).iter().any(|p| has_ext(p, "clpi"))
    {
        return false;
    }
    true
}

fn find_bdmv_dir(dir: &Path) -> Option<PathBuf> {
    if !dir.is_dir() {
        return None;
    }
    if name_is(dir, "BDMV") && is_avchd_bdmv(dir) {
        return Some(dir.to_path_buf());
    }
    if let Some(bdmv) = child_dir(dir, "BDMV")
        && is_avchd_bdmv(&bdmv)
    {
        return Some(bdmv);
    }
    if let Some(avchd) = child_dir(dir, "AVCHD")
        && let Some(bdmv) = child_dir(&avchd, "BDMV")
        && is_avchd_bdmv(&bdmv)
    {
        return Some(bdmv);
    }
    if let Some(private) = child_dir(dir, "PRIVATE")
        && let Some(avchd) = child_dir(&private, "AVCHD")
        && let Some(bdmv) = child_dir(&avchd, "BDMV")
        && is_avchd_bdmv(&bdmv)
    {
        return Some(bdmv);
    }
    None
}

fn resolve_bdmv(bdmv: &Path) -> Option<AvchdFolder> {
    if !is_avchd_bdmv(bdmv) {
        return None;
    }
    let stream_dir = child_dir(bdmv, "STREAM")?;
    let mts_files: Vec<PathBuf> = dir_files(&stream_dir)
        .into_iter()
        .filter(|p| has_ext(p, "mts"))
        .collect();
    if mts_files.is_empty() {
        return None;
    }

    let mut by_stem: HashMap<String, usize> = HashMap::with_capacity(mts_files.len());
    for (index, file) in mts_files.iter().enumerate() {
        if let Some(stem) = file.file_stem().and_then(|s| s.to_str()) {
            by_stem.entry(stem.to_ascii_uppercase()).or_insert(index);
        }
    }

    // Chains of clips that continue each other seamlessly, from every playlist.
    let mut chains: Vec<Vec<(usize, f64)>> = Vec::new();
    if let Some(playlist_dir) = child_dir(bdmv, "PLAYLIST") {
        let mpl_files = dir_files(&playlist_dir)
            .into_iter()
            .filter(|p| has_ext(p, "mpl"));
        for mpl_path in mpl_files {
            let Some(items) = read_mpl(&mpl_path) else {
                continue;
            };
            let mut chain: Vec<(usize, f64)> = Vec::new();
            for (n, item) in items.iter().enumerate() {
                let index = by_stem.get(&item.clip.to_ascii_uppercase()).copied();
                // Only joins depend on the item being the whole clip: probe just those.
                let joins = item.seamless || items.get(n + 1).is_some_and(|next| next.seamless);
                let index = index.filter(|&i| !joins || is_whole_clip(&mts_files[i], item));
                let Some(index) = index else {
                    chains.push(std::mem::take(&mut chain));
                    continue;
                };
                if !(item.seamless && chain.iter().all(|(i, _)| *i != index)) {
                    chains.push(std::mem::take(&mut chain));
                }
                chain.push((index, item.duration_secs));
            }
            chains.push(chain);
        }
    }
    chains.retain(|c| !c.is_empty());
    // The longest continuation of a clip wins over shorter mentions of it in other playlists.
    chains.sort_by_key(|c| std::cmp::Reverse(c.len()));
    let mut claimed = vec![false; mts_files.len()];
    let mut rows: Vec<Vec<(usize, f64)>> = Vec::new();
    for chain in chains {
        if chain.iter().all(|(i, _)| !claimed[*i]) {
            for (i, _) in &chain {
                claimed[*i] = true;
            }
            rows.push(chain);
        }
    }
    for (i, taken) in claimed.iter().enumerate() {
        if !taken {
            rows.push(vec![(i, 0.0)]);
        }
    }
    // Recording order: by the first clip's place in the folder; clips keep playlist order inside a row.
    rows.sort_by_key(|row| row[0].0);

    let entries = rows.iter().map(|row| mts_files[row[0].0].clone()).collect();
    let recordings = rows
        .iter()
        .filter(|row| row.len() > 1)
        .map(|row| {
            row.iter()
                .map(|&(i, secs)| (mts_files[i].clone(), secs))
                .collect()
        })
        .collect();
    Some(AvchdFolder {
        entries,
        recordings,
    })
}

/// Whether a PlayItem covers its whole clip. A clip whose timestamps cannot be read counts as whole:
/// joined parts always play from their start to their end, never trimmed.
fn is_whole_clip(path: &Path, item: &PlayItem) -> bool {
    let Some((first, last)) = ts::video_pts_span(path) else {
        return true;
    };
    u64::from(item.in_ticks) * 2 <= first.saturating_add(TRIM_TOLERANCE)
        && u64::from(item.in_ticks) * 2 + TRIM_TOLERANCE >= first
        && (u64::from(item.out_ticks) * 2).abs_diff(last) <= TRIM_TOLERANCE
}

/// True when `dir` is or contains a playable AVCHD structure (and not a Blu-ray `BDMV`).
pub fn is_folder(dir: &Path) -> bool {
    find_bdmv_dir(dir).is_some()
}

pub(crate) fn resolve_folder(dir: &Path) -> Option<AvchdFolder> {
    let bdmv = find_bdmv_dir(dir)?;
    resolve_bdmv(&bdmv)
}

pub(crate) fn resolve_stream_dir(stream_dir: &Path) -> Option<AvchdFolder> {
    // A bare file name has an empty parent: resolve it before looking at folder names.
    let dir = if stream_dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        stream_dir
    };
    let dir = std::path::absolute(dir).ok()?;
    if !name_is(&dir, "STREAM") || !dir.is_dir() {
        return None;
    }
    let bdmv = dir.parent()?;
    if !name_is(bdmv, "BDMV") {
        return None;
    }
    resolve_bdmv(bdmv)
}

#[cfg(test)]
mod tests;
