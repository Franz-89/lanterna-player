//! Recently opened media, stored in `<data dir>/recent.json` alongside the resume table.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::util::{canonical_media_path, normalize_media_separators, now_secs, write_atomic};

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
        let entries = entries.into_iter()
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
        let bytes = serde_json::to_vec(&self.entries).map_err(|e| CoreError::Settings(e.to_string()))?;
        write_atomic(&self.path, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_twenty_and_moves_matches_to_the_front_with_new_progress() {
        let dir = tempfile::tempdir().unwrap();
        let mut list = RecentList::load(dir.path());
        for i in 0..21 {
            let path = dir.path().join(format!("{i}.mkv"));
            std::fs::write(&path, b"x").unwrap();
            list.touch(&path, f64::from(i), 100.0);
        }
        let path = dir.path().join("1.mkv");
        list.touch(&path, 30.0, 120.0);
        list.save().unwrap();
        let mut list = RecentList::load(dir.path());
        let entries = list.entries_existing();
        assert_eq!(entries.len(), MAX_RECENT_ENTRIES);
        assert_eq!(entries[0].path, path);
        assert_eq!(entries[0].position, 30.0);
        assert_eq!(entries[0].duration, 120.0);
        assert!(entries[0].opened_at > 0);
        assert!(entries[1].path.ends_with("20.mkv"));
        assert!(entries[19].path.ends_with("2.mkv"));
    }

    #[test]
    fn compares_missing_paths_using_platform_case_and_separators() {
        let dir = tempfile::tempdir().unwrap();
        let mut list = RecentList::load(dir.path());
        let native = dir.path().join("media").join("Movie.mkv");
        let alternate = dir.path().join("media/Movie.mkv");
        list.touch(&alternate, 1.0, 10.0);
        list.touch(&native, 2.0, 10.0);
        assert_eq!(list.entries().len(), 1);
        let lower = dir.path().join("media/movie.mkv");
        list.touch(&lower, 3.0, 10.0);
        assert_eq!(list.entries().len(), if cfg!(windows) { 1 } else { 2 });
        assert_eq!(list.entries()[0].path.as_os_str(), lower.as_os_str());
        assert_eq!(list.entries()[0].position, 3.0);
    }

    #[test]
    fn canonicalizes_existing_paths_for_touch_and_load() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("movie.mkv");
        let alias = dir.path().join("sub").join("..").join("movie.mkv");
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(&file, b"x").unwrap();
        let mut list = RecentList::load(dir.path());
        list.touch(&file, 1.0, 10.0);
        let first = list.entries()[0].clone();
        list.touch(&alias, 2.0, 10.0);
        assert_eq!(list.entries().len(), 1);
        list.entries.push(first); // A legacy list could contain both spellings.
        list.save().unwrap();
        let list = RecentList::load(dir.path());
        assert_eq!(list.entries().len(), 1);
        assert_eq!(list.entries()[0].path.as_os_str(), alias.as_os_str());
        assert_eq!(list.entries()[0].position, 2.0);
    }

    #[test]
    fn missing_files_are_pruned_and_clear_persists_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let mut list = RecentList::load(dir.path());
        let file = dir.path().join("exists.mkv");
        std::fs::write(&file, b"x").unwrap();
        list.touch(&file, 0.0, 0.0);
        list.touch(&dir.path().join("missing.mkv"), 0.0, 0.0);
        list.touch(dir.path(), 0.0, 0.0);
        assert_eq!(list.entries().len(), 3);
        assert_eq!(list.entries_existing().len(), 1);
        list.save().unwrap();
        let mut list = RecentList::load(dir.path());
        assert_eq!(list.entries.len(), 1);
        assert_eq!(list.entries[0].path, file);
        list.clear();
        list.save().unwrap();
        assert!(RecentList::load(dir.path()).entries.is_empty());
        assert!(!dir.path().join("recent.json.tmp").exists());
    }

    #[test]
    fn corrupt_file_gives_empty_list() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(RECENT_FILE), "broken!").unwrap();
        assert!(RecentList::load(dir.path()).entries.is_empty());
    }
}
