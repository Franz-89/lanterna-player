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

/// Chunks that must agree on a language before it is fixed for the rest of the file.
pub const LANGUAGE_VOTES: usize = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Sidecar {
    version: u32,
    source: String,
    /// The settled language or, until then, the one most chunks were heard in.
    language: Option<String>,
    /// `language` is settled: every chunk is transcribed in it.
    #[serde(default)]
    language_locked: bool,
    /// Chunks transcribed before the language was settled, each in the language whisper heard.
    #[serde(default)]
    heard: Vec<Heard>,
    model: String,
    covered: Vec<(f64, f64)>,
    complete: bool,
}

/// A chunk whisper transcribed in the language it detected; `language` is set only when it was sure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Heard {
    start: f64,
    end: f64,
    language: Option<String>,
    lines: bool,
}

impl Sidecar {
    fn new(source: &Path) -> Self {
        Self {
            version: SIDECAR_VERSION,
            source: source.to_string_lossy().into_owned(),
            language: None,
            language_locked: false,
            heard: Vec::new(),
            model: String::new(),
            covered: Vec::new(),
            complete: false,
        }
    }
}

/// Languages heard with confidence, the most frequent first (ties in the order first heard).
fn tally(heard: &[Heard]) -> Vec<(&str, usize)> {
    let mut votes: Vec<(&str, usize)> = Vec::new();
    for language in heard.iter().filter_map(|h| h.language.as_deref()) {
        match votes.iter_mut().find(|(l, _)| *l == language) {
            Some((_, n)) => *n += 1,
            None => votes.push((language, 1)),
        }
    }
    votes.sort_by_key(|v| std::cmp::Reverse(v.1));
    votes
}

/// The language the chunks agree on, if any: at least [`LANGUAGE_VOTES`] of them and three quarters
/// of all the confident ones. One chunk of a name, music and a few words must not decide a film.
fn agreed(votes: &[(&str, usize)]) -> Option<String> {
    let total: usize = votes.iter().map(|v| v.1).sum();
    let &(language, n) = votes.first()?;
    (n >= LANGUAGE_VOTES && n * 4 >= total * 3).then(|| language.to_string())
}

/// The language most chunks were heard in so far, shown until one is settled: it needs two chunks
/// and no other language as frequent.
fn leading(votes: &[(&str, usize)]) -> Option<String> {
    let &(language, n) = votes.first()?;
    (n >= 2 && votes.get(1).is_none_or(|v| v.1 < n)).then(|| language.to_string())
}

/// `ranges` without `cut`.
fn subtract(ranges: &[(f64, f64)], cut: (f64, f64)) -> Vec<(f64, f64)> {
    let mut out = Vec::with_capacity(ranges.len() + 1);
    for &(s, e) in ranges {
        if e <= cut.0 || s >= cut.1 {
            out.push((s, e));
            continue;
        }
        if s < cut.0 {
            out.push((s, cut.0));
        }
        if e > cut.1 {
            out.push((cut.1, e));
        }
    }
    out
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

    /// Spoken language (ISO 639-1): the settled one or, until then, the one most chunks were heard in.
    pub fn language(&self) -> Option<&str> {
        self.sidecar.language.as_deref()
    }

    /// The language every further chunk is transcribed in: chosen by the user or agreed by enough chunks.
    /// `None` while whisper should still detect it.
    pub fn locked_language(&self) -> Option<&str> {
        self.sidecar.language.as_deref().filter(|_| self.sidecar.language_locked)
    }

    pub fn model(&self) -> &str {
        &self.sidecar.model
    }

    /// Records the model; written with the next chunk.
    pub fn set_model(&mut self, model: &str) {
        self.sidecar.model = model.to_string();
    }

    /// The user chose the spoken language: it is settled from the start. Written with the next chunk.
    pub fn lock_language(&mut self, language: &str) {
        self.sidecar.language = Some(language.to_string());
        self.sidecar.language_locked = true;
        self.sidecar.heard.clear();
    }

    /// Counts the chunk `range` that whisper transcribed in the language it detected: `language` when
    /// it was sure (see [`crate::speech::Transcript::confident_language`]), `lines` when it wrote any.
    /// Once enough chunks agree the language is settled, and the chunks with lines that were heard in
    /// another language (or with no sure language) are forgotten, so that they are transcribed again
    /// in it; those ranges are returned. Call before adding the chunk; written with it.
    pub fn note_heard(&mut self, range: (f64, f64), language: Option<&str>, lines: bool) -> Vec<(f64, f64)> {
        if self.sidecar.language_locked {
            return Vec::new();
        }
        self.sidecar.heard.push(Heard { start: range.0, end: range.1, language: language.map(str::to_string), lines });
        let votes = tally(&self.sidecar.heard);
        let Some(settled) = agreed(&votes) else {
            if let Some(lead) = leading(&votes) {
                self.sidecar.language = Some(lead);
            }
            return Vec::new();
        };
        let heard = std::mem::take(&mut self.sidecar.heard);
        let redo: Vec<(f64, f64)> = heard.iter().filter(|h| h.lines && h.language.as_deref() != Some(settled.as_str())).map(|h| (h.start, h.end)).collect();
        for &r in &redo {
            self.remove_cues_in(r);
            self.sidecar.covered = subtract(&self.sidecar.covered, r);
        }
        self.sidecar.language = Some(settled);
        self.sidecar.language_locked = true;
        redo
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
        cache.lock_language("en");
        cache.set_model("small");
        cache.add_chunk((30.0, 60.0), vec![Cue::new(31.0, 33.0, "Second")]).unwrap();
        cache.add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "First")]).unwrap();
        cache.add_chunk((70.0, 90.0), vec![]).unwrap();
        assert_eq!(cache.covered(), [(0.0, 60.0), (70.0, 90.0)]);
        assert!(cache.srt_path().is_file());

        let again = open(dir.path());
        assert_eq!(again.covered(), [(0.0, 60.0), (70.0, 90.0)]);
        assert_eq!(again.cues().iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["First", "Second"]);
        assert_eq!((again.language(), again.locked_language(), again.model()), (Some("en"), Some("en"), "small"));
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

    /// Adds a chunk of `secs` seconds starting at `start`, heard in `language`, with one line when `text` is set.
    fn heard(cache: &mut SubtitleCache, start: f64, language: Option<&str>, text: Option<&str>) -> Vec<(f64, f64)> {
        let range = (start, start + 30.0);
        let cues: Vec<Cue> = text.map(|t| Cue::new(start + 1.0, start + 2.0, t)).into_iter().collect();
        let redo = cache.note_heard(range, language, !cues.is_empty());
        cache.add_chunk(range, cues).unwrap();
        redo
    }

    #[test]
    fn one_early_chunk_does_not_fix_the_language_and_the_chunks_heard_wrong_are_done_again() {
        // 1917, Italian audio: a chunk of a shouted name and noise is heard as English first.
        let dir = tempfile::tempdir().unwrap();
        let mut c = open(dir.path());
        assert!(heard(&mut c, 0.0, None, None).is_empty());
        assert!(heard(&mut c, 30.0, None, Some(".")).is_empty());
        assert!(heard(&mut c, 60.0, Some("en"), Some("Blake. Blake. - Excuse me.")).is_empty());
        // One chunk is not enough to show a language, let alone to fix it.
        assert_eq!((c.language(), c.locked_language()), (None, None));
        assert!(heard(&mut c, 90.0, Some("it"), Some("Scelga un uomo.")).is_empty());
        assert!(heard(&mut c, 120.0, Some("it"), Some("Non perdete tempo!")).is_empty());
        assert_eq!((c.language(), c.locked_language()), (Some("it"), None));
        assert!(heard(&mut c, 150.0, None, None).is_empty());
        // The third Italian chunk settles it; the English one and the unsure one with a line are done again.
        assert_eq!(heard(&mut c, 180.0, Some("it"), Some("Sì, sergente.")), [(30.0, 60.0), (60.0, 90.0)]);
        assert_eq!((c.language(), c.locked_language()), (Some("it"), Some("it")));
        assert_eq!(c.covered(), [(0.0, 30.0), (90.0, 210.0)]);
        let texts: Vec<_> = c.cues().iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["Scelga un uomo.", "Non perdete tempo!", "Sì, sergente."]);
        // Settled for good, also after reopening: later chunks no longer vote.
        assert!(heard(&mut c, 210.0, Some("en"), Some("Okay.")).is_empty());
        let again = open(dir.path());
        assert_eq!((again.language(), again.locked_language()), (Some("it"), Some("it")));
        assert_eq!(again.covered(), [(0.0, 30.0), (90.0, 240.0)]);
    }

    #[test]
    fn the_language_is_settled_only_when_three_quarters_of_the_chunks_agree() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = open(dir.path());
        for (i, l) in ["it", "en", "it", "en", "it"].into_iter().enumerate() {
            heard(&mut c, i as f64 * 30.0, Some(l), Some("words"));
        }
        // 3 of 5 is not enough; the leader is shown.
        assert_eq!((c.language(), c.locked_language()), (Some("it"), None));
        heard(&mut c, 150.0, Some("it"), Some("words"));
        assert_eq!(c.locked_language(), None);
        // 5 of 7 is not either; 6 of 8 is.
        heard(&mut c, 180.0, Some("it"), Some("words"));
        assert_eq!(c.locked_language(), None);
        let redo = heard(&mut c, 210.0, Some("it"), Some("words"));
        assert_eq!(c.locked_language(), Some("it"));
        assert_eq!(redo, [(30.0, 60.0), (90.0, 120.0)]);
    }

    #[test]
    fn a_tie_shows_no_language_and_a_chosen_language_is_settled_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = open(dir.path());
        for (i, l) in ["en", "en", "it", "it"].into_iter().enumerate() {
            heard(&mut c, i as f64 * 30.0, Some(l), Some("words"));
        }
        // After en, en the leader is shown; the tie keeps it until one leads again.
        assert_eq!((c.language(), c.locked_language()), (Some("en"), None));
        c.lock_language("de");
        assert_eq!(c.locked_language(), Some("de"));
        assert!(c.note_heard((120.0, 150.0), Some("it"), true).is_empty());
        assert_eq!(c.locked_language(), Some("de"));
    }

    #[test]
    fn an_entry_saved_before_the_vote_detects_again() {
        let dir = tempfile::tempdir().unwrap();
        open(dir.path()).add_chunk((0.0, 30.0), vec![Cue::new(1.0, 2.0, "Hi")]).unwrap();
        let json = dir.path().join("abc.json");
        std::fs::write(&json, br#"{"version":1,"source":"","language":"en","model":"m","covered":[[0,30]],"complete":false}"#).unwrap();
        let c = open(dir.path());
        assert_eq!((c.language(), c.locked_language(), c.covered()), (Some("en"), None, &[(0.0, 30.0)][..]));
    }

    #[test]
    fn subtracting_a_range() {
        assert_eq!(subtract(&[(0.0, 100.0)], (30.0, 60.0)), [(0.0, 30.0), (60.0, 100.0)]);
        assert_eq!(subtract(&[(0.0, 30.0), (60.0, 90.0)], (30.0, 60.0)), [(0.0, 30.0), (60.0, 90.0)]);
        assert_eq!(subtract(&[(0.0, 30.0)], (0.0, 30.0)), []);
        assert_eq!(subtract(&[(10.0, 50.0)], (0.0, 20.0)), [(20.0, 50.0)]);
    }
}
