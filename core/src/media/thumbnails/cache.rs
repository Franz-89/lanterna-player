//! Housekeeping of the thumbnail cache folder, which belongs to Lanterna alone.
//!
//! The cache holds one folder per media file (named by `file_key`, 16 hexadecimal digits) with its
//! JPEGs, and one `.work-<pid>-<n>` scratch folder per running generator. Nothing else is ever
//! touched. Two rules keep it from growing for ever: scratch folders of dead processes go, and the
//! per-file folders are dropped, oldest first, when they are too old or the total is over the cap.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::common::util::{dir_size, remove_dir_if_exists};

/// The cache may hold this many bytes of per-file folders (about 25 000 thumbnails).
pub(super) const MAX_CACHE_BYTES: u64 = 500 * 1024 * 1024;
/// A per-file folder nothing was added to for this long is dropped (it is made again on demand).
pub(super) const MAX_FOLDER_AGE: Duration = Duration::from_secs(90 * 24 * 3600);
/// Where the system cannot tell whether a process runs, a scratch folder untouched for this long is
/// taken for a leftover.
#[cfg(not(unix))]
const STALE_WORK_AGE: Duration = Duration::from_secs(7 * 24 * 3600);

/// Prefix of a generator's scratch folder: `.work-<pid>-<n>`.
pub(super) const WORK_PREFIX: &str = ".work-";

/// Cleans `cache_dir` before a generator starts to fill it.
pub(super) fn tidy(cache_dir: &Path) {
    sweep_stale_work(cache_dir, &process_is_running);
    prune(
        cache_dir,
        MAX_CACHE_BYTES,
        MAX_FOLDER_AGE,
        SystemTime::now(),
    );
}

/// The process id in `.work-<pid>-<n>`.
fn work_pid(name: &str) -> Option<u32> {
    let rest = name.strip_prefix(WORK_PREFIX)?;
    let (pid, n) = rest.split_once('-')?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    pid.parse().ok()
}

/// Removes the scratch folders of processes `running` says are gone. The folder of a process that
/// runs (this one included) stays. Returns how many were removed.
pub(super) fn sweep_stale_work(cache_dir: &Path, running: &dyn Fn(u32, &Path) -> bool) -> usize {
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(pid) = work_pid(&name) else { continue };
        let path = entry.path();
        if path.is_dir() && !running(pid, &path) && remove_dir_if_exists(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Whether the process that owns the scratch folder `work` may still be running.
#[cfg(unix)]
fn process_is_running(pid: u32, _work: &Path) -> bool {
    use rustix::io::Errno;
    let Some(pid) = i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    else {
        return false;
    };
    // Signal 0 only checks: "no such process" is the one answer that means it is gone.
    !matches!(rustix::process::test_kill_process(pid), Err(Errno::SRCH))
}

/// Safe code cannot ask Windows whether a process runs, so a scratch folder counts as left over
/// when nothing in it changed for a week (a live generator rewrites its frame every few seconds
/// while it is used; a folder this old is not in use).
#[cfg(not(unix))]
fn process_is_running(_pid: u32, work: &Path) -> bool {
    newest_change(work)
        .and_then(|t| t.elapsed().ok())
        .is_none_or(|age| age < STALE_WORK_AGE)
}

/// 16 lowercase hexadecimal digits, the name of a per-file folder.
fn is_file_key(name: &str) -> bool {
    name.len() == 16
        && name
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The latest modification time of the files directly in `dir`; of the folder itself when it holds none
/// (a folder's own time also moves when a file is only read through a rename or removal).
fn newest_change(dir: &Path) -> Option<SystemTime> {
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
/// `max_bytes`. Returns how many were removed.
pub(super) fn prune(cache_dir: &Path, max_bytes: u64, max_age: Duration, now: SystemTime) -> usize {
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return 0;
    };
    let mut folders: Vec<Folder> = entries
        .flatten()
        .filter(|e| is_file_key(&e.file_name().to_string_lossy()) && e.path().is_dir())
        .map(|e| Folder {
            bytes: dir_size(&e.path()),
            changed: newest_change(&e.path()).unwrap_or(SystemTime::UNIX_EPOCH),
            path: e.path(),
        })
        .collect();
    folders.sort_by_key(|f| f.changed); // oldest first
    let mut total: u64 = folders.iter().map(|f| f.bytes).sum();
    let mut removed = 0;
    for f in folders {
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
