//! Remembered playback positions and preferences, stored in `<data dir>/resume.json`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::util::{file_key, now_secs, write_atomic};

/// File name inside the data directory.
pub const RESUME_FILE: &str = "resume.json";
/// Maximum number of remembered files.
pub const MAX_ENTRIES: usize = 1000;
/// Minimum length in seconds for remembering a position in an audio file.
pub const AUDIO_MIN_RESUME_DURATION: f64 = 1200.0;

/// A manual subtitle choice. An absent choice leaves selection to the language preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleTrackChoice {
    Off,
    Track(i64),
}

/// Manual playback preferences for one file. Remembered track choices take precedence over
/// automatic language selection. An unavailable track ID falls back to automatic selection.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct FilePrefs {
    /// Delay in seconds.
    pub sub_delay: Option<f64>,
    /// Delay in seconds.
    pub audio_delay: Option<f64>,
    pub audio_track: Option<i64>,
    pub subtitle_track: Option<SubtitleTrackChoice>,
    /// Rotation in degrees: 0, 90, 180 or 270.
    pub rotation: Option<u32>,
}

/// One remembered file. A zero duration means that only preferences are stored.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResumeEntry {
    pub position: f64,
    pub duration: f64,
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_delay: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_delay: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_track: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle_track: Option<SubtitleTrackChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<u32>,
}

impl ResumeEntry {
    fn preferences(&self) -> FilePrefs {
        FilePrefs {
            sub_delay: self.sub_delay,
            audio_delay: self.audio_delay,
            audio_track: self.audio_track,
            subtitle_track: self.subtitle_track,
            rotation: self.rotation,
        }
    }

    fn set_preferences(&mut self, prefs: FilePrefs) {
        self.sub_delay = prefs.sub_delay;
        self.audio_delay = prefs.audio_delay;
        self.audio_track = prefs.audio_track;
        self.subtitle_track = prefs.subtitle_track;
        self.rotation = prefs.rotation;
    }
}

impl FilePrefs {
    fn normalized(mut self) -> Self {
        self.sub_delay = self.sub_delay.filter(|delay| delay.is_finite() && *delay != 0.0);
        self.audio_delay = self.audio_delay.filter(|delay| delay.is_finite() && *delay != 0.0);
        self.rotation = self.rotation.filter(|r| matches!(r, 90 | 180 | 270));
        self
    }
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
    dirty: bool,
}

impl ResumeStore {
    /// Loads `<dir>/resume.json`; a missing or corrupt file gives an empty store.
    pub fn load(dir: &Path) -> ResumeStore {
        let path = dir.join(RESUME_FILE);
        let mut entries = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Disk>(&b).ok())
            .map(|d| d.entries)
            .unwrap_or_default();
        entries.retain(|_, entry| {
            let prefs = entry.preferences().normalized();
            entry.set_preferences(prefs);
            entry.duration != 0.0 || prefs != FilePrefs::default()
        });
        let mut store = ResumeStore { path, entries, dirty: false };
        store.prune();
        store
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
        if !position.is_finite() || !duration.is_finite() {
            self.clear_position(key);
            return;
        }
        let entry = self.entries.entry(key.to_string()).or_default();
        entry.position = position;
        entry.duration = duration;
        entry.updated_at = updated_at;
        self.dirty = true;
        self.prune();
    }

    /// Reads preferences using the same file identity as playback resume.
    /// An unreadable or unremembered file returns empty preferences.
    pub fn preferences(&self, path: &Path) -> FilePrefs {
        file_key(path).map_or_else(|_| FilePrefs::default(), |key| self.preferences_for_key(&key))
    }

    /// Replaces the file's preferences in memory. Call [`Self::save`] to persist them.
    /// Zero delays, non-finite delays, zero rotation and unsupported rotations are treated as unset.
    pub fn set_preferences(&mut self, path: &Path, prefs: FilePrefs) -> Result<()> {
        self.set_preferences_for_key(&file_key(path)?, prefs);
        Ok(())
    }

    pub(crate) fn preferences_for_key(&self, key: &str) -> FilePrefs {
        self.get(key).map_or_else(FilePrefs::default, ResumeEntry::preferences)
    }

    pub(crate) fn set_preferences_for_key(&mut self, key: &str, prefs: FilePrefs) {
        let prefs = prefs.normalized();
        if prefs == FilePrefs::default() && self.get(key).is_none_or(|entry| entry.duration == 0.0) {
            self.clear(key);
            return;
        }
        let entry = self.entries.entry(key.to_string()).or_default();
        if entry.preferences() == prefs {
            return;
        }
        entry.set_preferences(prefs);
        entry.updated_at = now_secs();
        self.dirty = true;
        self.prune();
    }

    fn prune(&mut self) {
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
        let changed = self.entries.remove(key).is_some();
        self.dirty |= changed;
        changed
    }

    /// Clears the playback position, retaining any file preferences. Returns true if changed.
    pub fn clear_position(&mut self, key: &str) -> bool {
        let Some(entry) = self.entries.get_mut(key) else { return false };
        if entry.preferences() == FilePrefs::default() {
            return self.clear(key);
        }
        let changed = entry.position != 0.0 || entry.duration != 0.0;
        entry.position = 0.0;
        entry.duration = 0.0;
        self.dirty |= changed;
        changed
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

    pub(crate) fn flush(&mut self) -> Result<()> {
        if self.dirty {
            self.save()?;
            self.dirty = false;
        }
        Ok(())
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
        assert!(r.should_resume(3419.0, 3600.0) && !r.should_resume(3420.0, 3600.0));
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
    fn legacy_entries_load_and_absent_preferences_stay_off_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(RESUME_FILE);
        std::fs::write(&path, r#"{"entries":{"key":{"position":100.0,"duration":600.0,"updated_at":1}}}"#).unwrap();
        let store = ResumeStore::load(dir.path());
        assert_eq!(store.resume_position("key", &ResumeRules::default()), Some(100.0));
        assert_eq!(store.get("key").unwrap().preferences(), FilePrefs::default());
        store.save().unwrap();
        let disk: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(disk["entries"]["key"].as_object().unwrap().len(), 3);
    }

    #[test]
    fn preferences_survive_short_files_position_updates_and_eof() {
        let dir = tempfile::tempdir().unwrap();
        let short = dir.path().join("short.mp3");
        let video = dir.path().join("video.mkv");
        for path in [&short, &video] {
            std::fs::write(path, b"x").unwrap();
        }
        let prefs = FilePrefs {
            sub_delay: Some(-0.2),
            audio_delay: Some(0.15),
            audio_track: Some(2),
            subtitle_track: Some(SubtitleTrackChoice::Off),
            rotation: Some(270),
        };
        let video_prefs = FilePrefs { subtitle_track: Some(SubtitleTrackChoice::Track(3)), ..prefs };
        let mut store = ResumeStore::load(dir.path());
        store.set_preferences(&short, prefs).unwrap();
        store.set_preferences(&video, video_prefs).unwrap();
        let key = file_key(&video).unwrap();
        store.set(&key, 100.0, 3600.0);
        assert_eq!(store.resume_position(&key, &ResumeRules::default()), Some(100.0));
        store.set(&key, 3580.0, 3600.0);
        assert_eq!(store.resume_position(&key, &ResumeRules::default()), None);
        assert!(store.clear_position(&key));
        assert!(!store.clear_position(&key));
        store.save().unwrap();

        let mut store = ResumeStore::load(dir.path());
        assert_eq!(store.len(), 2);
        assert_eq!(store.preferences(&short), prefs);
        assert_eq!(store.preferences(&video), video_prefs);
        assert_eq!(store.resume_position(&key, &ResumeRules::default()), None);
        store.set_preferences(&video, FilePrefs::default()).unwrap();
        assert_eq!(store.len(), 1);
        assert!(store.get(&key).is_none());
    }

    #[test]
    fn neutral_preferences_are_unset_and_leave_positions_intact() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ResumeStore::load(dir.path());
        let neutral = FilePrefs { sub_delay: Some(-0.0), audio_delay: Some(0.0), rotation: Some(0), ..FilePrefs::default() };
        store.set_preferences_for_key("key", FilePrefs { rotation: Some(90), ..FilePrefs::default() });
        store.set_preferences_for_key("key", neutral);
        assert!(store.is_empty());
        store.set("key", 100.0, 1000.0);
        store.set_preferences_for_key("key", neutral);
        assert_eq!(store.preferences_for_key("key"), FilePrefs::default());
        assert_eq!(store.resume_position("key", &ResumeRules::default()), Some(100.0));

        let old = r#"{"entries":{"key":{"position":0.0,"duration":0.0,"updated_at":1,"sub_delay":0.0,"rotation":0}}}"#;
        std::fs::write(dir.path().join(RESUME_FILE), old).unwrap();
        assert!(ResumeStore::load(dir.path()).is_empty());
    }

    #[test]
    fn preference_flush_batches_updates_and_retries_failed_writes() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ResumeStore::load(dir.path());
        let prefs = FilePrefs { audio_delay: Some(0.25), ..FilePrefs::default() };
        store.set_preferences_for_key("key", FilePrefs { audio_delay: Some(0.125), ..prefs });
        store.set_preferences_for_key("key", prefs);
        assert!(ResumeStore::load(dir.path()).is_empty());
        // The temporary file has a name of its own now; a directory in the place of the file fails the rename.
        let blocked_path = dir.path().join(RESUME_FILE);
        std::fs::create_dir(&blocked_path).unwrap();
        assert!(store.flush().is_err());
        std::fs::remove_dir(&blocked_path).unwrap();
        store.flush().unwrap();
        assert_eq!(ResumeStore::load(dir.path()).preferences_for_key("key"), prefs);
        assert!(!store.dirty);
    }

    #[test]
    fn preference_only_entries_count_towards_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ResumeStore::load(dir.path());
        store.set_preferences_for_key("old", FilePrefs { rotation: Some(90), ..FilePrefs::default() });
        store.set_at("old", 0.0, 0.0, 1);
        for i in 0..MAX_ENTRIES {
            store.set_at(&format!("k{i}"), 100.0, 1000.0, 2);
        }
        assert_eq!(store.len(), MAX_ENTRIES);
        assert!(store.get("old").is_none());
        store.set_preferences_for_key("new", FilePrefs { audio_track: Some(1), ..FilePrefs::default() });
        assert_eq!(store.len(), MAX_ENTRIES);
        assert!(store.get("new").is_some());
        assert!(store.get("k0").is_none());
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
