//! Remembered playback positions, stored in `<data dir>/resume.json`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::util::write_atomic;

/// File name inside the data directory.
pub const RESUME_FILE: &str = "resume.json";
/// Maximum number of remembered files.
pub const MAX_ENTRIES: usize = 1000;
/// Minimum length in seconds for remembering a position in an audio file.
pub const AUDIO_MIN_RESUME_DURATION: f64 = 1200.0;

/// One remembered position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResumeEntry {
    pub position: f64,
    pub duration: f64,
    pub updated_at: u64,
}

/// When a stored position is worth resuming. The defaults are the product rules; tests
/// relax them because the sample files are short.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResumeRules {
    /// Remember positions only in files at least this many seconds long.
    pub min_duration: f64,
    /// Resume only after this many seconds.
    pub min_position: f64,
    /// Resume only when at least this many seconds remain.
    pub end_margin: f64,
    /// Resume only below this fraction of the duration.
    pub max_fraction: f64,
}

impl Default for ResumeRules {
    fn default() -> Self {
        ResumeRules { min_duration: 0.0, min_position: 15.0, end_margin: 30.0, max_fraction: 0.95 }
    }
}

impl ResumeRules {
    pub(crate) fn accepts_duration(&self, duration: f64) -> bool {
        duration.is_finite() && duration > 0.0 && duration >= self.min_duration
    }

    /// True when `position` of `duration` should be resumed.
    pub fn should_resume(&self, position: f64, duration: f64) -> bool {
        position.is_finite() && self.accepts_duration(duration) && position > self.min_position && !self.is_near_end(position, duration)
    }

    /// True when `position` is so close to the end of `duration` that playing on from it makes no sense
    /// (less than `end_margin` seconds left, or past `max_fraction`): a resume, or a cast to a TV, starts
    /// from the beginning instead. False when the duration is unknown.
    pub fn is_near_end(&self, position: f64, duration: f64) -> bool {
        duration.is_finite() && duration > 0.0 && (position >= duration - self.end_margin || position >= duration * self.max_fraction)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Disk {
    #[serde(default)]
    entries: HashMap<String, ResumeEntry>,
}

/// In-memory copy of the resume file plus its location.
#[derive(Debug)]
pub struct ResumeStore {
    path: PathBuf,
    entries: HashMap<String, ResumeEntry>,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl ResumeStore {
    /// Loads `<dir>/resume.json`; a missing or corrupt file gives an empty store.
    pub fn load(dir: &Path) -> ResumeStore {
        let path = dir.join(RESUME_FILE);
        let entries = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Disk>(&b).ok())
            .map(|d| d.entries)
            .unwrap_or_default();
        ResumeStore { path, entries }
    }

    pub fn get(&self, key: &str) -> Option<&ResumeEntry> {
        self.entries.get(key)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Records a position stamped with the current time.
    pub fn set(&mut self, key: &str, position: f64, duration: f64) {
        self.set_at(key, position, duration, now_secs());
    }

    /// Records a position with an explicit timestamp; trims to [`MAX_ENTRIES`], oldest first.
    pub fn set_at(&mut self, key: &str, position: f64, duration: f64, updated_at: u64) {
        self.entries.insert(key.to_string(), ResumeEntry { position, duration, updated_at });
        if self.entries.len() > MAX_ENTRIES {
            let mut by_age: Vec<(u64, String)> =
                self.entries.iter().map(|(k, v)| (v.updated_at, k.clone())).collect();
            by_age.sort();
            let excess = self.entries.len() - MAX_ENTRIES;
            for (_, k) in by_age.into_iter().take(excess) {
                self.entries.remove(&k);
            }
        }
    }

    /// Removes an entry; returns true when it existed.
    pub fn clear(&mut self, key: &str) -> bool {
        self.entries.remove(key).is_some()
    }

    /// Position to resume at, if the stored one passes `rules`.
    pub fn resume_position(&self, key: &str, rules: &ResumeRules) -> Option<f64> {
        self.get(key).filter(|e| rules.should_resume(e.position, e.duration)).map(|e| e.position)
    }

    /// Writes the file atomically.
    pub fn save(&self) -> Result<()> {
        let disk = serde_json::json!({ "entries": &self.entries });
        let bytes = serde_json::to_vec(&disk).map_err(|e| CoreError::Settings(e.to_string()))?;
        write_atomic(&self.path, &bytes)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn near_end_is_the_resume_limit() {
        let r = ResumeRules::default();
        assert!(!r.is_near_end(600.0, 3600.0));
        assert!(r.is_near_end(3575.0, 3600.0), "within 30 s of the end");
        assert!(r.is_near_end(3600.0, 3600.0));
        // 95 % of a 10 h file comes before the last 30 s.
        assert!(r.is_near_end(34200.0, 36000.0) && !r.is_near_end(34100.0, 36000.0));
        assert!(!r.is_near_end(100.0, 0.0) && !r.is_near_end(100.0, f64::NAN), "unknown duration");
        // should_resume is the same limit seen from the other side.
        assert!(r.should_resume(3569.0, 3600.0) && !r.should_resume(3570.0, 3600.0));
    }

    use super::*;

    #[test]
    fn rules_default_thresholds() {
        let r = ResumeRules::default();
        assert!(!r.should_resume(10.0, 3600.0));
        assert!(!r.should_resume(15.0, 3600.0));
        assert!(r.should_resume(15.5, 3600.0));
        assert!(r.should_resume(1000.0, 3600.0));
        assert!(!r.should_resume(3575.0, 3600.0)); // within 30 s of the end
        assert!(!r.should_resume(80.0, 100.0)); // 20 s left
        assert!(!r.should_resume(96.0, 100.0));
        assert!(!r.should_resume(20.0, 0.0));
        assert!(!r.should_resume(f64::NAN, 100.0));
    }

    #[test]
    fn minimum_duration_is_inclusive_for_resume() {
        let r = ResumeRules { min_duration: AUDIO_MIN_RESUME_DURATION, ..ResumeRules::default() };
        assert_eq!(ResumeRules::default().min_duration, 0.0);
        assert!(!r.accepts_duration(1199.9));
        assert!(r.accepts_duration(1200.0));
        assert!(!r.should_resume(120.0, 1199.9));
        assert!(r.should_resume(120.0, 1200.0));
    }

    #[test]
    fn ninety_five_percent_rule_binds_for_long_files() {
        let r = ResumeRules::default();
        // 10 h file: 95 % is 34200 s, which is more than 30 s before the end only until 35970.
        assert!(r.should_resume(34000.0, 36000.0));
        assert!(!r.should_resume(34300.0, 36000.0));
    }

    #[test]
    fn roundtrip_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = ResumeStore::load(dir.path());
        assert!(s.is_empty());
        s.set("a", 100.0, 3600.0);
        s.set("b", 5.0, 3600.0);
        s.save().unwrap();
        let mut s2 = ResumeStore::load(dir.path());
        assert_eq!(s2.len(), 2);
        let r = ResumeRules::default();
        assert_eq!(s2.resume_position("a", &r), Some(100.0));
        assert_eq!(s2.resume_position("b", &r), None);
        assert_eq!(s2.resume_position("zzz", &r), None);
        assert!(s2.clear("a"));
        assert!(!s2.clear("a"));
        s2.save().unwrap();
        assert_eq!(ResumeStore::load(dir.path()).len(), 1);
    }

    #[test]
    fn keeps_at_most_1000_dropping_oldest() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = ResumeStore::load(dir.path());
        for i in 0..1005u64 {
            s.set_at(&format!("k{i}"), 100.0, 1000.0, 1000 + i);
        }
        assert_eq!(s.len(), MAX_ENTRIES);
        assert!(s.get("k0").is_none());
        assert!(s.get("k4").is_none());
        assert!(s.get("k5").is_some());
        assert!(s.get("k1004").is_some());
    }

    #[test]
    fn corrupt_file_gives_empty_store() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(RESUME_FILE), "{ not json").unwrap();
        assert!(ResumeStore::load(dir.path()).is_empty());
    }

    #[test]
    fn file_key_changes_with_content_size() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("v.mkv");
        std::fs::write(&p, b"abc").unwrap();
        let k1 = crate::util::file_key(&p).unwrap();
        assert_eq!(k1, crate::util::file_key(&p).unwrap());
        std::fs::write(&p, b"abcdef").unwrap();
        assert_ne!(k1, crate::util::file_key(&p).unwrap());
        assert!(crate::util::file_key(&dir.path().join("missing.mkv")).is_err());
    }
}
