//! Small helpers shared by the pure modules.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::error::Result;

/// Locks `m`, taking the data back from a poisoned mutex: a panicking thread must not take every other
/// user of the state down with it.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The size a picture is shown at before rotation: the height is kept and the width is scaled by
/// the pixel aspect ratio (mpv's convention), so 720x576 with PAR 64/45 gives 1024x576. A missing
/// value counts as square pixels.
pub(crate) fn display_size(w: u32, h: u32, par: Option<f64>) -> (u32, u32) {
    par.map_or((w, h), |par| stretched(w, h, par, 1.0))
}

/// [`display_size`] of pixels `wide` by `tall`, kept apart so that a ratio of whole numbers rounds
/// exactly. A non-finite or non-positive `wide` counts as square pixels.
pub(crate) fn stretched(w: u32, h: u32, wide: f64, tall: f64) -> (u32, u32) {
    if wide.is_finite() && wide > 0.0 && w > 0 {
        let scaled = (f64::from(w) * wide / tall).round();
        (scaled.clamp(1.0, f64::from(u32::MAX)) as u32, h)
    } else {
        (w, h)
    }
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

/// `\\?\C:\x` is `C:\x` and `\\?\UNC\server\share` is `\\server\share`; any other text has no such prefix.
pub(crate) fn without_verbatim_prefix(path: &str) -> Option<String> {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        return Some(format!(r"\\{unc}"));
    }
    let drive = path.strip_prefix(r"\\?\")?;
    let mut chars = drive.chars();
    (chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':'))
        .then(|| drive.to_string())
}

pub(crate) fn canonical_media_path(path: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(path).map(|p| normalize_media_separators(&p))
}

/// Directory containing a file, including a bare filename in the working directory.
pub(crate) fn folder(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// The folder of the application's own data: `%APPDATA%\Lanterna`, `~/Library/Application
/// Support/Lanterna` or the XDG data directory.
pub(crate) fn data_dir() -> PathBuf {
    dirs::data_dir().map_or_else(|| PathBuf::from(".lanterna"), |d| d.join("Lanterna"))
}

/// Whether this process may write `path`: change the file, or make files in the folder. `access` also
/// says no on a read-only mount, which is how the Flatpak shows the user's folders. On Windows the
/// answer is always yes: a save that cannot be written says so when it fails.
pub fn is_writable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        rustix::fs::access(path, rustix::fs::Access::WRITE_OK).is_ok()
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        true
    }
}

/// What reading one of the app's state files found.
pub(crate) enum StateFile {
    Missing,
    /// The file exists but could not be read (a drive that is away, a lock): it must not be
    /// replaced by what the session has in memory.
    Unreadable,
    Bytes(Vec<u8>),
}

pub(crate) fn read_state_file(path: &Path) -> StateFile {
    match std::fs::read(path) {
        Ok(bytes) => StateFile::Bytes(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => StateFile::Missing,
        Err(e) => {
            log::warn!("cannot read {}: {e}", path.display());
            StateFile::Unreadable
        }
    }
}

/// Keeps a copy of a state file that could not be understood in full, as `<name>.bad`, before the
/// next save replaces it.
pub(crate) fn set_aside_bad(path: &Path) {
    let mut bad = path.as_os_str().to_owned();
    bad.push(".bad");
    if let Err(e) = std::fs::copy(path, PathBuf::from(bad)) {
        log::warn!("cannot keep a copy of {}: {e}", path.display());
    }
}

/// A name for a temporary file next to `target`: `<target>.<pid>-<n>.tmp`, unique in the process, so two
/// writers never share it. [`sweep_stale_tmp`] removes the ones a dead process left.
pub(crate) fn temp_path(target: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut tmp = target.as_os_str().to_owned();
    tmp.push(format!(
        ".{}-{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    PathBuf::from(tmp)
}

/// How often the rename of [`write_atomic`] is tried when the target is busy.
const RENAME_TRIES: u32 = 8;

/// Writes `bytes` to `path` through a temporary file in the same directory, then renames it. The
/// temporary name is unique (process id and a counter), so two writers never share it. The rename is
/// tried a few times: a player may hold the file open without `FILE_SHARE_DELETE`, and so may a virus
/// scanner, for a moment. The temporary file is removed when the write fails.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = temp_path(path);
    let written = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()
    })();
    let result = written
        .and_then(|()| rename_with_retries(&tmp, path, RENAME_TRIES, Duration::from_millis(40)));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(result?)
}

/// Removes the temporary files a [`write_atomic`] call left in `dir` when the process died before
/// the rename: names `<file>.<pid>-<n>.tmp` older than `max_age`. A write takes milliseconds, so
/// anything old is a leftover. Returns how many were removed.
pub fn sweep_stale_tmp(dir: &Path, max_age: Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_atomic_tmp_name(&name) {
            continue;
        }
        let old = entry
            .metadata()
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= max_age);
        if old && std::fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// `<file>.<pid>-<n>.tmp`, the name [`write_atomic`] gives its temporary file.
fn is_atomic_tmp_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".tmp") else {
        return false;
    };
    let Some((_, tail)) = stem.rsplit_once('.') else {
        return false;
    };
    matches!(tail.split_once('-'), Some((pid, n))
        if !pid.is_empty() && !n.is_empty()
            && pid.bytes().all(|b| b.is_ascii_digit())
            && n.bytes().all(|b| b.is_ascii_digit()))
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

/// What identifies a media file for a cache key: its absolute path (canonical when it can be),
/// size in bytes and modification time in nanoseconds since the epoch (0 when unknown).
pub(crate) fn file_identity(path: &Path) -> std::io::Result<(PathBuf, u64, u128)> {
    let abs = canonical_media_path(path)
        .or_else(|_| std::path::absolute(path).map(|p| normalize_media_separators(&p)))?;
    let meta = std::fs::metadata(&abs)?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Ok((abs, meta.len(), mtime))
}

/// Stable key for a media file: hash of absolute path, size and modification time.
pub(crate) fn file_key(path: &Path) -> Result<String> {
    let (abs, size, mtime) = file_identity(path)?;
    let text = format!("{}|{}|{}", abs.to_string_lossy(), size, mtime);
    Ok(format!("{:016x}", fnv1a64(text.as_bytes())))
}

/// Removes `dir` and everything under it; a folder that is already gone is not an error.
pub(crate) fn remove_dir_if_exists(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// True for the two error kinds a socket read or write reports when its timeout expires.
pub(crate) fn is_timeout(kind: std::io::ErrorKind) -> bool {
    matches!(
        kind,
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    )
}

/// Total size in bytes of the files under `dir`, recursively; 0 when it does not exist.
pub(crate) fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.metadata() {
            Ok(meta) if meta.is_dir() => dir_size(&entry.path()),
            Ok(meta) => meta.len(),
            Err(_) => 0,
        })
        .sum()
}

/// The 32 bytes a 64-digit hexadecimal text stands for (a SHA-256 digest), or `None`.
pub fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    // `from_str_radix` takes a leading `+`, so the digits are checked first.
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// A zero-filled buffer of `len` bytes whose pages the system gives lazily (a header that promises
/// gigabytes costs nothing until they are written), or `None` when the system refuses the size
/// instead of the process aborting.
#[allow(unsafe_code)]
pub fn zeroed_bytes(len: usize) -> Option<Vec<u8>> {
    if len == 0 {
        return Some(Vec::new());
    }
    let layout = std::alloc::Layout::array::<u8>(len).ok()?;
    // SAFETY: `layout` has a non-zero size. The pointer comes from the global allocator with the
    // layout of `len` bytes of `u8` (alignment 1), is checked for null, and its bytes are zeroed,
    // so a `Vec<u8>` of length and capacity `len` owns it and frees it with the same layout.
    unsafe {
        let ptr = std::alloc::alloc_zeroed(layout);
        (!ptr.is_null()).then(|| Vec::from_raw_parts(ptr, len, len))
    }
}

/// The bytes a normal user can still write on the volume that holds `path` (or, when `path` is
/// not there yet, its nearest existing parent). `None` when the system does not say.
pub fn free_space(path: &Path) -> Option<u64> {
    let existing = path.ancestors().find(|p| p.exists())?;
    free_space_of(existing)
}

#[cfg(unix)]
fn free_space_of(dir: &Path) -> Option<u64> {
    let stat = rustix::fs::statvfs(dir).ok()?;
    Some(stat.f_bavail.saturating_mul(stat.f_frsize))
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn free_space_of(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;

    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is a NUL-terminated path that outlives the call; `free` is a valid out pointer
    // and the other two out parameters are optional.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&raw mut free), None, None) }
        .ok()
        .map(|()| free)
}

#[cfg(test)]
mod zeroed_tests {
    #[test]
    fn a_zeroed_buffer_is_zero_and_an_absurd_size_is_refused() {
        let v = super::zeroed_bytes(1000).unwrap();
        assert_eq!((v.len(), v.iter().all(|&b| b == 0)), (1000, true));
        assert!(super::zeroed_bytes(0).unwrap().is_empty());
        assert!(super::zeroed_bytes(usize::MAX).is_none());
    }
}

#[cfg(test)]
mod tests;
