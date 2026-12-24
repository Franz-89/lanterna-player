//! Shared pruning helpers for per-file cache directories keyed by `file_key`.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::common::util::{dir_size, remove_dir_if_exists};

/// 16 lowercase hexadecimal digits, the name of a per-file folder.
fn is_file_key(name: &str) -> bool {
    name.len() == 16
        && name
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The latest modification time of the files directly in `dir`; of the folder itself when it holds none
/// (a folder's own time also moves when a file is only read through a rename or removal).
pub(crate) fn newest_change(dir: &Path) -> Option<SystemTime> {
    let own = std::fs::metadata(dir).and_then(|m| m.modified()).ok();
    let files = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.metadata().ok()?.modified().ok());
    files.max().or(own)
}

struct Folder {
    path: PathBuf,
    bytes: u64,
    changed: SystemTime,
}

/// Drops per-file folders older than `max_age`, then the oldest ones until the rest fits in
/// `max_bytes`. A folder whose name equals `keep` is never removed, even when it alone is over
/// the limit. Returns how many were removed.
pub(crate) fn prune(
    cache_dir: &Path,
    max_bytes: u64,
    max_age: Duration,
    now: SystemTime,
    keep: Option<&str>,
) -> usize {
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return 0;
    };
    let mut folders: Vec<(String, Folder)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !is_file_key(&name) || !e.path().is_dir() {
                return None;
            }
            let path = e.path();
            Some((
                name,
                Folder {
                    bytes: dir_size(&path),
                    changed: newest_change(&path).unwrap_or(SystemTime::UNIX_EPOCH),
                    path,
                },
            ))
        })
        .collect();
    folders.sort_by_key(|(_, f)| f.changed); // oldest first
    let mut total: u64 = folders.iter().map(|(_, f)| f.bytes).sum();
    let mut removed = 0;
    for (name, f) in folders {
        if keep == Some(name.as_str()) {
            continue;
        }
        let age = now.duration_since(f.changed).unwrap_or_default();
        if (age > max_age || total > max_bytes) && remove_dir_if_exists(&f.path).is_ok() {
            total = total.saturating_sub(f.bytes);
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests;
