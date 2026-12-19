//! Recently opened media, stored in `<data dir>/recent.json` alongside the resume table.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::common::util::{
    canonical_media_path, normalize_media_separators, now_secs, write_atomic,
};
use crate::error::{CoreError, Result};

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
}

fn recent_key(path: &Path) -> std::ffi::OsString {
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

impl RecentList {
    /// Loads the list from the same profile data directory used by [`crate::ResumeStore::load`].
    /// A missing or corrupt file gives an empty list. Canonicalization can block on network paths.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(RECENT_FILE);
        let entries = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<RecentEntry>>(&bytes).ok())
            .unwrap_or_default();
        let mut seen = HashSet::new();
        let entries = entries
            .into_iter()
            .filter(|entry| seen.insert(recent_key(&entry.path)))
            .take(MAX_RECENT_ENTRIES)
            .collect();
        Self { path, entries }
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
    }

    /// Returns the cached list without checking the filesystem.
    pub fn entries(&self) -> &[RecentEntry] {
        &self.entries
    }

    /// Drops paths that no longer point to a file and returns the remaining entries.
    /// Call this off the UI thread, since checking a network path can block.
    pub fn entries_existing(&mut self) -> &[RecentEntry] {
        self.entries.retain(|entry| entry.path.is_file());
        &self.entries
    }

    /// Empties the list. Call [`Self::save`] to persist the change.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Writes the list atomically.
    pub fn save(&self) -> Result<()> {
        let bytes =
            serde_json::to_vec(&self.entries).map_err(|e| CoreError::Settings(e.to_string()))?;
        write_atomic(&self.path, &bytes)
    }
}

#[cfg(test)]
mod tests;
