//! Remembered playback positions and preferences, stored in `<data dir>/resume.json`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::common::util::{StateFile, now_secs, read_state_file, set_aside_bad, write_atomic};
use crate::error::{CoreError, Result};

use crate::media::address::source_key;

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
    /// User-selected playback speed. None uses the default on a direct open.
    pub speed: Option<f64>,
}

/// An embedded track ID is stable for the same file. External tracks can be added in any order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum SubtitleRef {
    Embedded(i64),
    External(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SyncSelection {
    pub original: SubtitleRef,
    pub file: PathBuf,
    pub title: String,
    pub original_delay: f64,
    pub selected: bool,
}

/// Subtitle choices whose paths and timing need to survive reopening the file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitlePrefs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) primary_external: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) secondary: Option<SubtitleRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secondary_delay: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secondary_position: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) synchronized: Option<SyncSelection>,
}

impl SubtitlePrefs {
    pub fn can_undo_sync(&self) -> bool {
        self.synchronized.is_some()
    }

    /// Whether a track has to be added or selected when the file opens again.
    pub(crate) fn has_tracks(&self) -> bool {
        self.primary_external.is_some() || self.secondary.is_some() || self.synchronized.is_some()
    }

    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    #[serde(default, skip_serializing_if = "SubtitlePrefs::is_empty")]
    pub subtitles: SubtitlePrefs,
    /// The log-colour conversion chosen for the file (`LogColors::id`). Kept as text so an entry
    /// written by a later version still loads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_colors: Option<String>,
}

impl ResumeEntry {
    fn preferences(&self) -> FilePrefs {
        FilePrefs {
            sub_delay: self.sub_delay,
            audio_delay: self.audio_delay,
            audio_track: self.audio_track,
            subtitle_track: self.subtitle_track,
            rotation: self.rotation,
            speed: self.speed,
        }
    }

    fn set_preferences(&mut self, prefs: FilePrefs) {
        self.sub_delay = prefs.sub_delay;
        self.audio_delay = prefs.audio_delay;
        self.audio_track = prefs.audio_track;
        self.subtitle_track = prefs.subtitle_track;
        self.rotation = prefs.rotation;
        self.speed = prefs.speed;
    }
}

impl FilePrefs {
    fn normalized(mut self) -> Self {
        self.sub_delay = self
            .sub_delay
            .filter(|delay| delay.is_finite() && *delay != 0.0);
        self.audio_delay = self
            .audio_delay
            .filter(|delay| delay.is_finite() && *delay != 0.0);
        self.speed = self.speed.filter(|v| (0.25..=4.0).contains(v) && *v != 1.0);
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
        ResumeRules {
            min_duration: 0.0,
            min_position: 15.0,
            end_margin: 30.0,
            max_fraction: 0.95,
        }
    }
}

impl ResumeRules {
    pub(crate) fn accepts_duration(&self, duration: f64) -> bool {
        duration.is_finite() && duration > 0.0 && duration >= self.min_duration
    }

    /// True when `position` of `duration` should be resumed.
    pub fn should_resume(&self, position: f64, duration: f64) -> bool {
        position.is_finite()
            && self.accepts_duration(duration)
            && position > self.min_position
            && !self.is_near_end(position, duration)
    }

    /// True when `position` is so close to the end of `duration` that playing on from it makes no sense
    /// (less than `end_margin` seconds left, or past `max_fraction`): a resume, or a cast to a TV, starts
    /// from the beginning instead. False when the duration is unknown.
    pub fn is_near_end(&self, position: f64, duration: f64) -> bool {
        duration.is_finite()
            && duration > 0.0
            && (position >= duration - self.end_margin || position >= duration * self.max_fraction)
    }
}

/// Reads the entries of a resume file one by one, so one bad entry does not take the others
/// down. The flag is true when something could not be understood.
fn parse_entries(bytes: &[u8]) -> (HashMap<String, ResumeEntry>, bool) {
    let Ok(serde_json::Value::Object(mut root)) = serde_json::from_slice(bytes) else {
        return (HashMap::new(), true);
    };
    let raw = match root.remove("entries") {
        None => return (HashMap::new(), false),
        Some(serde_json::Value::Object(raw)) => raw,
        Some(_) => return (HashMap::new(), true),
    };
    let mut skipped = false;
    let entries = raw
        .into_iter()
        .filter_map(|(key, value)| match serde_json::from_value(value) {
            Ok(entry) => Some((key, entry)),
            Err(_) => {
                skipped = true;
                None
            }
        })
        .collect();
    (entries, skipped)
}

/// Drops the oldest entries beyond [`MAX_ENTRIES`].
fn prune_oldest(entries: &mut HashMap<String, ResumeEntry>) {
    if entries.len() > MAX_ENTRIES {
        let mut by_age: Vec<(u64, String)> = entries
            .iter()
            .map(|(k, v)| (v.updated_at, k.clone()))
            .collect();
        by_age.sort();
        let excess = entries.len() - MAX_ENTRIES;
        for (_, k) in by_age.into_iter().take(excess) {
            entries.remove(&k);
        }
    }
}

/// In-memory copy of the resume file plus its location.
#[derive(Debug)]
pub struct ResumeStore {
    path: PathBuf,
    entries: HashMap<String, ResumeEntry>,
    dirty: bool,
    /// Keys this session knows: those in the file when it was read and those it removed. One of
    /// them missing from memory must not come back from disk; any other key found only on disk
    /// was added by another running instance.
    known_keys: HashSet<String>,
    /// The file exists but could not be read: saving would replace it with what is in memory.
    unreadable: bool,
}

impl ResumeStore {
    /// Loads `<dir>/resume.json`; a missing file gives an empty store. An entry that cannot be
    /// read is skipped (the whole file is kept as `resume.json.bad` first). A file that cannot be
    /// read at all is left alone: nothing is saved over it.
    pub fn load(dir: &Path) -> ResumeStore {
        let path = dir.join(RESUME_FILE);
        let mut unreadable = false;
        let mut entries = match read_state_file(&path) {
            StateFile::Missing => HashMap::new(),
            StateFile::Unreadable => {
                unreadable = true;
                HashMap::new()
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
        entries.retain(|_, entry| {
            let prefs = entry.preferences().normalized();
            entry.set_preferences(prefs);
            entry.duration != 0.0
                || prefs != FilePrefs::default()
                || !entry.subtitles.is_empty()
                || entry.log_colors.is_some()
        });
        let known_keys = entries.keys().cloned().collect();
        let mut store = ResumeStore {
            path,
            entries,
            dirty: false,
            known_keys,
            unreadable,
        };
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
        source_key(path).map_or_else(
            |_| FilePrefs::default(),
            |key| self.preferences_for_key(&key),
        )
    }

    /// Replaces the file's preferences in memory. Call [`Self::save`] to persist them.
    /// Zero delays, non-finite delays, zero rotation and unsupported rotations are treated as unset.
    pub fn set_preferences(&mut self, path: &Path, prefs: FilePrefs) -> Result<()> {
        self.set_preferences_for_key(&source_key(path)?, prefs);
        Ok(())
    }

    pub(crate) fn preferences_for_key(&self, key: &str) -> FilePrefs {
        self.get(key)
            .map_or_else(FilePrefs::default, ResumeEntry::preferences)
    }

    pub(crate) fn set_preferences_for_key(&mut self, key: &str, prefs: FilePrefs) {
        let prefs = prefs.normalized();
        if prefs == FilePrefs::default()
            && self.get(key).is_none_or(|entry| {
                entry.duration == 0.0 && entry.subtitles.is_empty() && entry.log_colors.is_none()
            })
        {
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

    pub(crate) fn subtitle_preferences(&self, key: &str) -> SubtitlePrefs {
        self.get(key)
            .map(|entry| entry.subtitles.clone())
            .unwrap_or_default()
    }

    pub(crate) fn set_subtitle_preferences(&mut self, key: &str, prefs: SubtitlePrefs) {
        if self.subtitle_preferences(key) == prefs {
            return;
        }
        let entry = self.entries.entry(key.to_string()).or_default();
        if prefs.is_empty()
            && entry.duration == 0.0
            && entry.preferences() == FilePrefs::default()
            && entry.log_colors.is_none()
        {
            self.clear(key);
        } else {
            entry.subtitles = prefs;
            entry.updated_at = now_secs();
            self.dirty = true;
            self.prune();
        }
    }

    /// The remembered log-colour choice of a file, as `LogColors::id` text.
    pub(crate) fn log_colors(&self, key: &str) -> Option<String> {
        self.get(key).and_then(|entry| entry.log_colors.clone())
    }

    /// Remembers (`Some`) or forgets (`None`) the log-colour choice of a file.
    pub(crate) fn set_log_colors(&mut self, key: &str, id: Option<String>) {
        if self.log_colors(key) == id {
            return;
        }
        let Some(id) = id else {
            let entry = self.entries.get_mut(key);
            if let Some(entry) = entry {
                entry.log_colors = None;
                let bare = entry.duration == 0.0
                    && entry.subtitles.is_empty()
                    && entry.preferences() == FilePrefs::default();
                if bare {
                    self.clear(key);
                } else {
                    self.dirty = true;
                }
            }
            return;
        };
        let entry = self.entries.entry(key.to_string()).or_default();
        entry.log_colors = Some(id);
        entry.updated_at = now_secs();
        self.dirty = true;
        self.prune();
    }

    fn prune(&mut self) {
        prune_oldest(&mut self.entries);
    }

    /// Removes an entry; returns true when it existed.
    pub fn clear(&mut self, key: &str) -> bool {
        let changed = self.entries.remove(key).is_some();
        if changed {
            self.known_keys.insert(key.to_string());
        }
        self.dirty |= changed;
        changed
    }

    /// Clears the playback position, retaining any file preferences. Returns true if changed.
    pub fn clear_position(&mut self, key: &str) -> bool {
        let Some(entry) = self.entries.get_mut(key) else {
            return false;
        };
        if entry.preferences() == FilePrefs::default()
            && entry.subtitles.is_empty()
            && entry.log_colors.is_none()
        {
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
        self.get(key)
            .filter(|e| rules.should_resume(e.position, e.duration))
            .map(|e| e.position)
    }

    /// Writes the file atomically. Entries that another running instance saved since this one
    /// loaded are kept, and for a file both have, the newest wins.
    pub fn save(&self) -> Result<()> {
        if self.unreadable {
            return Err(CoreError::Settings(format!(
                "{} could not be read; it is left as it is",
                self.path.display()
            )));
        }
        let mut merged = self.entries.clone();
        if let StateFile::Bytes(bytes) = read_state_file(&self.path) {
            for (key, theirs) in parse_entries(&bytes).0 {
                match merged.get(&key) {
                    Some(ours) if ours.updated_at >= theirs.updated_at => {}
                    Some(_) => {
                        merged.insert(key, theirs);
                    }
                    None if !self.known_keys.contains(&key) => {
                        merged.insert(key, theirs);
                    }
                    None => {}
                }
            }
        }
        prune_oldest(&mut merged);
        let disk = serde_json::json!({ "entries": &merged });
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
mod tests;
