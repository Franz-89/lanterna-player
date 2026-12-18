//! Small helpers shared by the pure modules.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::error::Result;

pub(crate) fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Use the native separator without changing letter case or resolving the path.
pub(crate) fn normalize_media_separators(path: &Path) -> PathBuf {
    if std::path::MAIN_SEPARATOR == '\\'
        && let Some(text) = path.to_str()
        && text.contains('/')
    {
        return PathBuf::from(text.replace('/', "\\"));
    }
    path.to_path_buf()
}

pub(crate) fn canonical_media_path(path: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(path).map(|p| normalize_media_separators(&p))
}

/// How often the rename of [`write_atomic`] is tried when the target is busy.
const RENAME_TRIES: u32 = 8;

/// Writes `bytes` to `path` through a temporary file in the same directory, then renames it. The
/// temporary name is unique (process id and a counter), so two writers never share it. The rename is
/// tried a few times: a player may hold the file open without `FILE_SHARE_DELETE`, and so may a virus
/// scanner, for a moment. The temporary file is removed when the write fails.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}-{}.tmp", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
    let tmp = std::path::PathBuf::from(tmp);
    let written = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()
    })();
    let result = written.and_then(|()| rename_with_retries(&tmp, path, RENAME_TRIES, Duration::from_millis(40)));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(result?)
}

fn rename_with_retries(from: &Path, to: &Path, tries: u32, pause: Duration) -> std::io::Result<()> {
    let mut attempt = 1;
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if attempt >= tries => return Err(e),
            Err(_) => {
                attempt += 1;
                std::thread::sleep(pause);
            }
        }
    }
}

/// 64-bit FNV-1a: stable across Rust versions and platforms, unlike `DefaultHasher`.
pub(crate) fn fnv1a64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Stable key for a media file: hash of absolute path, size and modification time.
pub(crate) fn file_key(path: &Path) -> Result<String> {
    let abs = canonical_media_path(path).or_else(|_| std::path::absolute(path).map(|p| normalize_media_separators(&p)))?;
    let meta = std::fs::metadata(&abs)?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let text = format!("{}|{}|{}", abs.to_string_lossy(), meta.len(), mtime);
    Ok(format!("{:016x}", fnv1a64(text.as_bytes())))
}

/// Total size in bytes of the files under `dir`, recursively; 0 when it does not exist.
pub(crate) fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|entry| match entry.metadata() {
            Ok(meta) if meta.is_dir() => dir_size(&entry.path()),
            Ok(meta) => meta.len(),
            Err(_) => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leftovers(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".tmp")).collect()
    }

    #[test]
    fn writers_of_one_file_never_share_a_temporary_name() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("a.srt");
        let writers: Vec<_> = (0..8)
            .map(|i| {
                let target = target.clone();
                std::thread::spawn(move || {
                    for _ in 0..20 {
                        write_atomic(&target, format!("writer {i}\n").repeat(500).as_bytes()).unwrap();
                    }
                })
            })
            .collect();
        for w in writers {
            w.join().unwrap();
        }
        let text = std::fs::read_to_string(&target).unwrap();
        assert!(text.lines().all(|l| l == text.lines().next().unwrap()) && text.lines().count() == 500, "a torn file");
        assert!(leftovers(dir.path()).is_empty());
    }

    #[test]
    fn a_failed_write_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("occupied");
        std::fs::create_dir(&target).unwrap();
        assert!(write_atomic(&target, b"x").is_err());
        assert!(leftovers(dir.path()).is_empty());
    }

    /// A player that holds the file open without `FILE_SHARE_DELETE` blocks the rename until it lets go.
    #[cfg(windows)]
    #[test]
    fn a_busy_target_is_waited_for() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("a.srt");
        std::fs::write(&target, b"old").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&target).unwrap(); // FILE_SHARE_READ only
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            drop(held);
        });
        write_atomic(&target, b"new").unwrap();
        release.join().unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert!(leftovers(dir.path()).is_empty());
    }
}
