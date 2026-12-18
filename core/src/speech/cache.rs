//! Generated subtitles on disk: `<key>.srt` (what mpv loads) and `<key>.json` (what is covered).
//! One entry per file, audio track and target language, so a translation is a second entry.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::planner::{GAP_EPS, merge_ranges};
use super::srt::{self, Cue};
use crate::error::{CoreError, Result};
use crate::util::{canonical_media_path, dir_size, fnv1a64, normalize_media_separators, write_atomic};

const SIDECAR_VERSION: u32 = 1;

/// `%LOCALAPPDATA%\Lanterna\subtitles`.
pub fn default_subtitles_dir() -> PathBuf {
    dirs::data_local_dir().map_or_else(|| PathBuf::from(".lanterna"), |d| d.join("Lanterna")).join("subtitles")
}

/// Stable key of a media file, audio track and target language (`auto` for the original speech,
/// else a tag such as `it`). The path is compared ignoring case on Windows.
pub fn cache_key(media: &Path, size: u64, mtime_nanos: u128, audio_track: i64, language: &str) -> String {
    let path = normalize_media_separators(media).to_string_lossy().into_owned();
    #[cfg(windows)]
    let path = path.to_lowercase();
    let language = language.trim().to_lowercase();
    let language = if language.is_empty() { "auto" } else { &language };
    let text = format!("{path}|{size}|{mtime_nanos}|{audio_track}|{language}");
    format!("{:016x}", fnv1a64(text.as_bytes()))
}

/// [`cache_key`] of a file on disk: canonical path, size and modification time.
pub fn cache_key_for_file(media: &Path, audio_track: i64, language: &str) -> Result<String> {
    let abs = canonical_media_path(media).or_else(|_| std::path::absolute(media).map(|p| normalize_media_separators(&p)))?;
    let meta = std::fs::metadata(&abs)?;
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    Ok(cache_key(&abs, meta.len(), mtime, audio_track, language))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Sidecar {
    version: u32,
    source: String,
    language: Option<String>,
    model: String,
    covered: Vec<(f64, f64)>,
    complete: bool,
}

impl Sidecar {
    fn new(source: &Path) -> Self {
        Self { version: SIDECAR_VERSION, source: source.to_string_lossy().into_owned(), language: None, model: String::new(), covered: Vec::new(), complete: false }
    }
}

#[derive(Debug)]
pub struct SubtitleCache {
    srt_path: PathBuf,
    json_path: PathBuf,
    sidecar: Sidecar,
    cues: Vec<Cue>,
}

impl SubtitleCache {
    /// Loads the entry `key` from `dir`, or starts an empty one. An old, corrupt or half-written
    /// entry (no sidecar, other version, missing SRT) is ignored and starts over; nothing is deleted
    /// until the next [`Self::add_chunk`].
    pub fn open(dir: &Path, key: &str, source: &Path) -> Self {
        let srt_path = dir.join(format!("{key}.srt"));
        let json_path = dir.join(format!("{key}.json"));
        let loaded = std::fs::read(&json_path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Sidecar>(&b).ok())
            .filter(|s| s.version == SIDECAR_VERSION)
            .and_then(|s| {
                let text = std::fs::read(&srt_path).ok()?;
                Some((s, srt::parse(&String::from_utf8_lossy(&text))))
            });
        let (mut sidecar, cues) = loaded.unwrap_or_else(|| (Sidecar::new(source), Vec::new()));
        sidecar.covered = merge_ranges(sidecar.covered, GAP_EPS);
        Self { srt_path, json_path, sidecar, cues }
    }

    /// The SRT file mpv loads; it exists after the first [`Self::add_chunk`].
    pub fn srt_path(&self) -> &Path {
        &self.srt_path
    }

    pub fn cues(&self) -> &[Cue] {
        &self.cues
    }

    /// Ranges already done, sorted and merged.
    pub fn covered(&self) -> &[(f64, f64)] {
        &self.sidecar.covered
    }

    /// Language detected by whisper (ISO 639-1), once known.
    pub fn language(&self) -> Option<&str> {
        self.sidecar.language.as_deref()
    }

    pub fn model(&self) -> &str {
        &self.sidecar.model
    }

    /// Records the detected language and the model; written with the next chunk.
    pub fn set_info(&mut self, language: Option<&str>, model: &str) {
        if let Some(language) = language {
            self.sidecar.language = Some(language.to_string());
        }
        self.sidecar.model = model.to_string();
    }

    /// Adds the cues of a finished chunk and its range, then writes the SRT and the sidecar, each
    /// through a temporary file and a rename.
    pub fn add_chunk(&mut self, range: (f64, f64), cues: Vec<Cue>) -> Result<()> {
        if !(range.0.is_finite() && range.1.is_finite() && range.1 > range.0) {
            return Err(CoreError::InvalidArgument(format!("bad chunk range {range:?}")));
        }
        self.add_chunk_ranges(&[range], cues)
    }

    /// Like [`Self::add_chunk`] for a chunk that is only partly done: `done` are the stretches of it
    /// that count as covered, the rest is tried again by a later run. Stretches that are empty or
    /// invalid are ignored, and at least one must be valid.
    pub fn add_chunk_ranges(&mut self, done: &[(f64, f64)], cues: Vec<Cue>) -> Result<()> {
        let valid: Vec<(f64, f64)> = done.iter().copied().filter(|r| r.0.is_finite() && r.1.is_finite() && r.1 > r.0).collect();
        if valid.is_empty() && !done.is_empty() {
            return Err(CoreError::InvalidArgument(format!("bad chunk ranges {done:?}")));
        }
        self.cues = srt::merge(std::mem::take(&mut self.cues), cues);
        let mut covered = std::mem::take(&mut self.sidecar.covered);
        covered.extend(valid);
        self.sidecar.covered = merge_ranges(covered, GAP_EPS);
        self.save()
    }

    /// Forgets the cues that start inside `[range.0, range.1)`: a chunk done again replaces them. The change
    /// is written with the next chunk.
    pub fn remove_cues_in(&mut self, range: (f64, f64)) {
        self.cues.retain(|c| !(c.start >= range.0 && c.start < range.1));
    }

    /// Everything from 0 to `duration` is covered (or [`Self::mark_complete`] was called).
    pub fn is_complete(&self, duration: f64) -> bool {
        self.sidecar.complete
            || (duration.is_finite() && duration > 0.0 && self.sidecar.covered.first().is_some_and(|r| r.0 <= GAP_EPS && r.1 >= duration - GAP_EPS) && self.sidecar.covered.len() == 1)
    }

    /// Remembers that the whole file is done; written at once.
    pub fn mark_complete(&mut self) -> Result<()> {
        self.sidecar.complete = true;
        self.save()
    }

    fn save(&self) -> Result<()> {
        write_atomic(&self.srt_path, srt::write(&self.cues).as_bytes())?;
        let json = serde_json::to_vec_pretty(&self.sidecar).map_err(|e| CoreError::Settings(e.to_string()))?;
        write_atomic(&self.json_path, &json)
    }

    /// Bytes used by all generated subtitles.
    pub fn space_used(dir: &Path) -> u64 {
        dir_size(dir)
    }

    /// Deletes all generated subtitles. A missing folder is not an error.
    pub fn remove_all(dir: &Path) -> Result<()> {
        match std::fs::remove_dir_all(dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(dir: &Path) -> SubtitleCache {
        SubtitleCache::open(dir, "abc", Path::new("C:/films/a.mkv"))
    }

    #[test]
    fn a_partly_done_chunk_covers_only_the_done_stretches_and_a_retry_replaces_its_cues() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = open(dir.path());
        // Lines at 2 s and 12 s; the one at 12 s could not be translated and keeps its original text.
        c.add_chunk_ranges(&[(0.0, 11.5), (14.0, 30.0)], vec![Cue::new(2.0, 4.0, "Ciao"), Cue::new(12.0, 13.0, "Hello again")]).unwrap();
        assert_eq!(c.covered(), [(0.0, 11.5), (14.0, 30.0)]);
        assert!(!c.is_complete(30.0));
        // The retry covers the gap and replaces the original with the translation.
        c.remove_cues_in((11.5, 14.0));
        c.add_chunk_ranges(&[(11.5, 14.0)], vec![Cue::new(12.0, 13.0, "Di nuovo")]).unwrap();
        assert!(c.is_complete(30.0));
        let texts: Vec<_> = c.cues().iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["Ciao", "Di nuovo"]);
        assert!(c.add_chunk_ranges(&[(5.0, 5.0)], vec![]).is_err());
        assert!(c.add_chunk_ranges(&[], vec![]).is_ok());
    }

    #[test]
    fn key_is_stable_and_depends_on_every_input() {
        let p = Path::new("/films/a.mkv");
        let base = cache_key(p, 10, 20, 1, "auto");
        assert_eq!(base, cache_key(p, 10, 20, 1, "auto"));
        assert_eq!(base, cache_key(p, 10, 20, 1, "  AUTO "));
        assert_eq!(base, cache_key(p, 10, 20, 1, ""));
        assert_eq!(base.len(), 16);
        for other in [cache_key(Path::new("/films/b.mkv"), 10, 20, 1, "auto"), cache_key(p, 11, 20, 1, "auto"), cache_key(p, 10, 21, 1, "auto"), cache_key(p, 10, 20, 2, "auto"), cache_key(p, 10, 20, 1, "it")] {
            assert_ne!(base, other);
        }
        // The language tag is case-insensitive.
        assert_eq!(cache_key(Path::new("x"), 1, 2, 3, "en"), cache_key(Path::new("x"), 1, 2, 3, "EN"));
    }

    #[cfg(windows)]
    #[test]
    fn key_ignores_path_case_on_windows() {
        assert_eq!(cache_key(Path::new("C:/Films/A.mkv"), 1, 2, 1, "it"), cache_key(Path::new("c:\\films\\a.MKV"), 1, 2, 1, "it"));
    }

    #[test]
    fn key_for_a_real_file_changes_with_its_content_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.mkv");
        std::fs::write(&f, b"one").unwrap();
        let k1 = cache_key_for_file(&f, 1, "auto").unwrap();
        assert_eq!(k1, cache_key_for_file(&f, 1, "auto").unwrap());
        std::fs::write(&f, b"longer").unwrap();
        assert_ne!(k1, cache_key_for_file(&f, 1, "auto").unwrap());
        assert!(cache_key_for_file(&dir.path().join("missing.mkv"), 1, "auto").is_err());
    }

    #[test]
    fn chunks_are_stored_merged_and_reloaded() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = open(dir.path());
        assert!(cache.covered().is_empty() && cache.cues().is_empty());
        cache.set_info(Some("en"), "small");
        cache.add_chunk((30.0, 60.0), vec![Cue::new(31.0, 33.0, "Second")]).unwrap();
        cache.add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "First")]).unwrap();
        cache.add_chunk((70.0, 90.0), vec![]).unwrap();
        assert_eq!(cache.covered(), [(0.0, 60.0), (70.0, 90.0)]);
        assert!(cache.srt_path().is_file());

        let again = open(dir.path());
        assert_eq!(again.covered(), [(0.0, 60.0), (70.0, 90.0)]);
        assert_eq!(again.cues().iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["First", "Second"]);
        assert_eq!((again.language(), again.model()), (Some("en"), "small"));
        assert!(std::fs::read_to_string(again.srt_path()).unwrap().contains("00:00:31,000 --> 00:00:33,000"));
    }

    #[test]
    fn redoing_a_chunk_does_not_duplicate_cues() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = open(dir.path());
        cache.add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "Hi")]).unwrap();
        cache.add_chunk((0.0, 30.0), vec![Cue::new(1.1, 2.1, "Hi")]).unwrap();
        assert_eq!(cache.cues().len(), 1);
    }

    #[test]
    fn completeness_from_ranges_or_flag() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = open(dir.path());
        cache.add_chunk((0.0, 50.0), vec![]).unwrap();
        assert!(!cache.is_complete(100.0));
        cache.add_chunk((50.0, 99.9), vec![]).unwrap();
        assert!(cache.is_complete(100.0));
        assert!(!cache.is_complete(0.0) && !cache.is_complete(f64::NAN));
        let dir2 = tempfile::tempdir().unwrap();
        let mut flagged = open(dir2.path());
        flagged.mark_complete().unwrap();
        assert!(open(dir2.path()).is_complete(5000.0));
    }

    #[test]
    fn bad_ranges_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = open(dir.path());
        assert!(cache.add_chunk((5.0, 5.0), vec![]).is_err());
        assert!(cache.add_chunk((0.0, f64::NAN), vec![]).is_err());
    }

    #[test]
    fn corrupt_or_old_sidecars_start_over() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = open(dir.path());
        cache.add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "Hi")]).unwrap();
        let json = dir.path().join("abc.json");

        std::fs::write(&json, b"{not json").unwrap();
        assert!(open(dir.path()).covered().is_empty());
        std::fs::write(&json, br#"{"version":99,"source":"","language":null,"model":"","covered":[[0,30]],"complete":false}"#).unwrap();
        assert!(open(dir.path()).covered().is_empty());
        // Valid sidecar but the SRT is gone: the coverage would lie, so start over.
        cache.add_chunk((0.0, 30.0), vec![]).unwrap();
        std::fs::remove_file(dir.path().join("abc.srt")).unwrap();
        assert!(open(dir.path()).covered().is_empty());
        // Starting over then works and replaces the broken files.
        let mut fresh = open(dir.path());
        fresh.add_chunk((0.0, 10.0), vec![]).unwrap();
        assert_eq!(open(dir.path()).covered(), [(0.0, 10.0)]);
    }

    #[test]
    fn space_used_and_remove_all() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("subtitles");
        assert_eq!(SubtitleCache::space_used(&sub), 0);
        let mut cache = SubtitleCache::open(&sub, "k", Path::new("a.mkv"));
        cache.add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "Hi")]).unwrap();
        assert!(SubtitleCache::space_used(&sub) > 0);
        SubtitleCache::remove_all(&sub).unwrap();
        assert!(!sub.exists());
        SubtitleCache::remove_all(&sub).unwrap();
    }
}
