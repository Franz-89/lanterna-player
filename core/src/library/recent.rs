//! Recently opened media, stored in `<data dir>/recent.json` alongside the resume table.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::common::util::{
    StateFile, canonical_media_path, normalize_media_separators, now_secs, read_state_file,
    set_aside_bad, write_atomic,
};
use crate::error::{CoreError, Result};

use crate::media::address;

pub const RECENT_FILE: &str = "recent.json";
pub const MAX_RECENT_ENTRIES: usize = 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecentEntry {
    pub path: PathBuf,
    /// Playback position in seconds.
    pub position: f64,
    /// Duration in seconds.
    pub duration: f64,
    /// Unix timestamp in seconds.
    pub opened_at: u64,
}

/// The most recently opened files, newest first.
#[derive(Debug)]
pub struct RecentList {
    path: PathBuf,
    entries: Vec<RecentEntry>,
    /// Keys this session knows: those in the file when it was read and those opened since. One
    /// missing from memory now was removed by this session; one that is only on disk was added by
    /// another running instance.
    known_keys: HashSet<OsString>,
    /// The file exists but could not be read: saving would replace it with what is in memory.
    unreadable: bool,
}

/// Reads the entries of a recent file one by one, so one bad entry does not take the others
/// down. The flag is true when something could not be understood.
fn parse_entries(bytes: &[u8]) -> (Vec<RecentEntry>, bool) {
    let Ok(raw) = serde_json::from_slice::<Vec<serde_json::Value>>(bytes) else {
        return (Vec::new(), true);
    };
    let mut skipped = false;
    let entries = raw
        .into_iter()
        .filter_map(|value| match serde_json::from_value(value) {
            Ok(entry) => Some(entry),
            Err(_) => {
                skipped = true;
                None
            }
        })
        .collect();
    (entries, skipped)
}

fn recent_key(path: &Path) -> OsString {
    if let Some(address) = address::from_path(path) {
        return address.into();
    }
    let path = canonical_media_path(path).unwrap_or_else(|_| normalize_media_separators(path));
    #[cfg(windows)]
    return path.to_string_lossy().to_lowercase().into();
    #[cfg(not(windows))]
    path.into_os_string()
}

/// True when both paths name the same file the way the list compares them: canonical when the
/// files exist, ignoring case on Windows. Canonicalization can block on network paths.
pub fn same_recent_file(a: &Path, b: &Path) -> bool {
    recent_key(a) == recent_key(b)
}

/// How many files "Continue watching" shows at most.
pub const CONTINUE_LIMIT: usize = 5;

/// Fraction of the file from which it counts as watched to the end.
const FINISHED_FRACTION: f64 = 0.95;

/// How the start screen decides what is left to continue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContinuePolicy {
    /// Seconds before the end from which a file counts as finished.
    pub end_margin: f64,
    /// Compare the watched fraction against the threshold in `f64` instead of `f32`. The `f32`
    /// result is what the Rust apps draw; macOS evaluates it as a `CGFloat` (a `f64`), so entries
    /// right at the threshold can classify differently.
    pub wide_progress: bool,
}

impl Default for ContinuePolicy {
    /// The Rust apps: the resume rules' end margin, `f32` progress.
    fn default() -> Self {
        Self {
            end_margin: crate::ResumeRules::default().end_margin,
            wide_progress: false,
        }
    }
}

fn watched(entry: &RecentEntry) -> f64 {
    if entry.duration > 0.0 && entry.duration.is_finite() && entry.position.is_finite() {
        (entry.position / entry.duration).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// How far into the file the entry is, 0..=1; 0 when the numbers cannot be trusted.
pub fn progress(entry: &RecentEntry) -> f32 {
    watched(entry) as f32
}

/// A file watched to the end has nothing to continue: it stays in the recent list only.
pub fn is_finished(entry: &RecentEntry, policy: ContinuePolicy) -> bool {
    let at_end = if policy.wide_progress {
        watched(entry) >= FINISHED_FRACTION
    } else {
        progress(entry) >= FINISHED_FRACTION as f32
    };
    at_end
        || (entry.position > 0.0
            && entry.duration.is_finite()
            && entry.position.is_finite()
            && entry.duration - entry.position < policy.end_margin)
}

/// Where "Continue watching" resumes the entry; `None` when it starts from the beginning (never
/// started, or finished).
pub fn continue_position(entry: &RecentEntry, policy: ContinuePolicy) -> Option<f64> {
    (watched(entry) > 0.0 && !is_finished(entry, policy)).then_some(entry.position)
}

/// The rows of "Continue watching": the first [`CONTINUE_LIMIT`] unfinished entries, in the order
/// given (newest first).
pub fn continue_entries(entries: &[RecentEntry], policy: ContinuePolicy) -> Vec<RecentEntry> {
    entries
        .iter()
        .filter(|e| !is_finished(e, policy))
        .take(CONTINUE_LIMIT)
        .cloned()
        .collect()
}

/// An older Windows version stored a network address as a path under the folder it was started
/// from (`C:\\work\\https:\\host\\v\\a.mp4` for `https://host/v/a.mp4`). The address is put back
/// with the entry's position; when the rest does not make a valid address the entry is dropped.
fn repaired_address(mut entry: RecentEntry) -> Option<RecentEntry> {
    let Some(text) = entry.path.to_str() else {
        return Some(entry);
    };
    let bytes = text.as_bytes();
    let drive_path = bytes.len() > 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    if !drive_path || address::from_path(&entry.path).is_some() {
        return Some(entry);
    }
    let parts: Vec<&str> = text.split(['\\', '/']).collect();
    let Some(at) = parts
        .iter()
        .position(|p| p.eq_ignore_ascii_case("http:") || p.eq_ignore_ascii_case("https:"))
    else {
        return Some(entry);
    };
    let rebuilt = format!(
        "{}//{}",
        parts[at].to_ascii_lowercase(),
        parts[at + 1..].join("/")
    );
    if address::from_path(Path::new(&rebuilt)).is_none() {
        log::warn!("recent files: dropping an address that was stored as a path: {text}");
        return None;
    }
    entry.path = PathBuf::from(rebuilt);
    Some(entry)
}

impl RecentList {
    /// Loads the list from the same profile data directory used by [`crate::ResumeStore::load`].
    /// A missing file gives an empty list; an entry that cannot be read is skipped (the whole file
    /// is kept as `recent.json.bad` first). A file that cannot be read at all is left alone:
    /// nothing is saved over it. Canonicalization can block on network paths.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(RECENT_FILE);
        let mut unreadable = false;
        let entries = match read_state_file(&path) {
            StateFile::Missing => Vec::new(),
            StateFile::Unreadable => {
                unreadable = true;
                Vec::new()
            }
            StateFile::Bytes(bytes) => {
                let (entries, damaged) = parse_entries(&bytes);
                if damaged {
                    log::warn!("{} has unreadable parts; a copy is kept", path.display());
                    set_aside_bad(&path);
                }
                entries
            }
        };
        let mut seen = HashSet::new();
        let entries: Vec<RecentEntry> = entries
            .into_iter()
            .filter_map(repaired_address)
            .filter(|entry| seen.insert(recent_key(&entry.path)))
            .take(MAX_RECENT_ENTRIES)
            .collect();
        Self {
            path,
            entries,
            known_keys: seen,
            unreadable,
        }
    }

    /// Moves a file to the front, comparing canonical paths when available and ignoring case on
    /// Windows. The supplied path is kept for display. Canonicalization can block on network paths.
    pub fn touch(&mut self, path: &Path, position: f64, duration: f64) {
        let key = recent_key(path);
        self.entries.retain(|entry| recent_key(&entry.path) != key);
        self.entries.insert(
            0,
            RecentEntry {
                path: path.to_path_buf(),
                position: if position.is_finite() { position } else { 0.0 },
                duration: if duration.is_finite() { duration } else { 0.0 },
                opened_at: now_secs(),
            },
        );
        self.entries.truncate(MAX_RECENT_ENTRIES);
        self.known_keys.insert(key);
    }

    /// Returns the cached list without checking the filesystem.
    pub fn entries(&self) -> &[RecentEntry] {
        &self.entries
    }

    /// The entries whose file still exists, for display. The list itself is left whole: a file on
    /// a drive that is not connected right now keeps its place and its history.
    /// Call this off the UI thread, since checking a network path can block.
    pub fn existing_entries(&self) -> Vec<RecentEntry> {
        self.entries
            .iter()
            .filter(|entry| address::from_path(&entry.path).is_some() || entry.path.is_file())
            .cloned()
            .collect()
    }

    /// Empties the list. Call [`Self::save`] to persist the change.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Writes the list atomically. Files another running instance added since this one loaded
    /// are kept, and for a file both have, the newest wins. A path that is not valid text cannot
    /// be written to the file: that entry is left out instead of failing the whole save.
    pub fn save(&self) -> Result<()> {
        if self.unreadable {
            return Err(CoreError::Settings(format!(
                "{} could not be read; it is left as it is",
                self.path.display()
            )));
        }
        let mut merged = self.entries.clone();
        if let StateFile::Bytes(bytes) = read_state_file(&self.path) {
            // Each path is resolved once: resolving can block on a network share.
            let mut place: HashMap<OsString, usize> = HashMap::new();
            for (i, e) in merged.iter().enumerate() {
                place.entry(recent_key(&e.path)).or_insert(i);
            }
            for theirs in parse_entries(&bytes).0 {
                let key = recent_key(&theirs.path);
                if let Some(&i) = place.get(&key) {
                    if merged[i].opened_at < theirs.opened_at {
                        merged[i] = theirs;
                    }
                } else if !self.known_keys.contains(&key) {
                    place.insert(key, merged.len());
                    merged.push(theirs);
                }
            }
            merged.sort_by_key(|e| std::cmp::Reverse(e.opened_at));
            merged.truncate(MAX_RECENT_ENTRIES);
        }
        let writable: Vec<&RecentEntry> = merged
            .iter()
            .filter(|entry| entry.path.to_str().is_some())
            .collect();
        let bytes =
            serde_json::to_vec(&writable).map_err(|e| CoreError::Settings(e.to_string()))?;
        write_atomic(&self.path, &bytes)
    }
}

#[cfg(test)]
mod tests;
