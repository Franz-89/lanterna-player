//! Generated subtitles on disk: `<key>.srt` (what mpv loads) and `<key>.json` (what is covered).
//! One entry per file, audio track and target language, so a translation is a second entry.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::planner::{GAP_EPS, merge_ranges};
use super::srt::{self, Cue};
use crate::common::util::{
    dir_size, file_identity, fnv1a64, normalize_media_separators, remove_dir_if_exists,
    sweep_stale_tmp, write_atomic,
};
use crate::error::{CoreError, Result};

const SIDECAR_VERSION: u32 = 1;

/// `%LOCALAPPDATA%\Lanterna\subtitles`.
pub fn default_subtitles_dir() -> PathBuf {
    dirs::data_local_dir()
        .map_or_else(|| PathBuf::from(".lanterna"), |d| d.join("Lanterna"))
        .join("subtitles")
}

/// Stable key of a media file, audio track and target language (`auto` for the original speech,
/// else a tag such as `it`). The path is compared ignoring case on Windows.
pub fn cache_key(
    media: &Path,
    size: u64,
    mtime_nanos: u128,
    audio_track: i64,
    language: &str,
) -> String {
    let path = normalize_media_separators(media)
        .to_string_lossy()
        .into_owned();
    #[cfg(windows)]
    let path = path.to_lowercase();
    let language = language.trim().to_lowercase();
    let language = if language.is_empty() {
        "auto"
    } else {
        &language
    };
    let text = format!("{path}|{size}|{mtime_nanos}|{audio_track}|{language}");
    format!("{:016x}", fnv1a64(text.as_bytes()))
}

/// [`cache_key`] of a file on disk: canonical path, size and modification time.
pub fn cache_key_for_file(media: &Path, audio_track: i64, language: &str) -> Result<String> {
    let (abs, size, mtime) = file_identity(media)?;
    Ok(cache_key(&abs, size, mtime, audio_track, language))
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

/// Times in an SRT are rounded to the millisecond, the borders of the stretches are not.
const BORDER_SLACK: f64 = 0.01;

/// The line that starts at `start` belongs to the stretch `range`. Of two stretches that touch, one
/// only takes a line: the one that begins at its start.
pub(super) fn starts_in(start: f64, range: (f64, f64)) -> bool {
    start >= range.0 - BORDER_SLACK && start < range.1 - BORDER_SLACK
}

/// `ranges` without `cut`.
pub(super) fn subtract(ranges: &[(f64, f64)], cut: (f64, f64)) -> Vec<(f64, f64)> {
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

/// A temporary file of an interrupted save older than this is removed when an entry is opened.
const STALE_TMP_AGE: std::time::Duration = std::time::Duration::from_secs(3600);

impl SubtitleCache {
    /// Loads the entry `key` from `dir`, or starts an empty one. An old, corrupt or half-written
    /// entry (no sidecar, other version, missing SRT) is ignored and starts over; nothing is deleted
    /// until the next [`Self::add_chunk`]. Temporary files of a save that was cut short (a crash, a
    /// power loss) and are over an hour old are removed from the folder.
    pub fn open(dir: &Path, key: &str, source: &Path) -> Self {
        sweep_stale_tmp(dir, STALE_TMP_AGE);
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
        Self {
            srt_path,
            json_path,
            sidecar,
            cues,
        }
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

    /// The language most chunks were surely heard in, also when too few were heard to show it: what
    /// names a file made from a short recording. `None` on a tie.
    pub fn heard_language(&self) -> Option<&str> {
        let votes = tally(&self.sidecar.heard);
        let &(language, n) = votes.first()?;
        votes.get(1).is_none_or(|v| v.1 < n).then_some(language)
    }

    /// The language every further chunk is transcribed in: chosen by the user or agreed by enough chunks.
    /// `None` while whisper should still detect it.
    pub fn locked_language(&self) -> Option<&str> {
        self.sidecar
            .language
            .as_deref()
            .filter(|_| self.sidecar.language_locked)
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
    pub fn note_heard(
        &mut self,
        range: (f64, f64),
        language: Option<&str>,
        lines: bool,
    ) -> Vec<(f64, f64)> {
        if self.sidecar.language_locked {
            return Vec::new();
        }
        self.sidecar.heard.push(Heard {
            start: range.0,
            end: range.1,
            language: language.map(str::to_string),
            lines,
        });
        let votes = tally(&self.sidecar.heard);
        let Some(settled) = agreed(&votes) else {
            if let Some(lead) = leading(&votes) {
                self.sidecar.language = Some(lead);
            }
            return Vec::new();
        };
        let heard = std::mem::take(&mut self.sidecar.heard);
        let redo: Vec<(f64, f64)> = heard
            .iter()
            .filter(|h| h.lines && h.language.as_deref() != Some(settled.as_str()))
            .map(|h| (h.start, h.end))
            .collect();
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
            return Err(CoreError::InvalidArgument(format!(
                "bad chunk range {range:?}"
            )));
        }
        self.add_chunk_ranges(&[range], cues)
    }

    /// Like [`Self::add_chunk`] for a chunk that is only partly done: `done` are the stretches of it
    /// that count as covered, the rest is tried again by a later run. Stretches that are empty or
    /// invalid are ignored, and at least one must be valid.
    pub fn add_chunk_ranges(&mut self, done: &[(f64, f64)], cues: Vec<Cue>) -> Result<()> {
        let valid: Vec<(f64, f64)> = done
            .iter()
            .copied()
            .filter(|r| r.0.is_finite() && r.1.is_finite() && r.1 > r.0)
            .collect();
        if valid.is_empty() && !done.is_empty() {
            return Err(CoreError::InvalidArgument(format!(
                "bad chunk ranges {done:?}"
            )));
        }
        self.cues = srt::merge(std::mem::take(&mut self.cues), cues);
        let mut covered = std::mem::take(&mut self.sidecar.covered);
        covered.extend(valid);
        self.sidecar.covered = merge_ranges(covered, GAP_EPS);
        self.save()
    }

    /// Forgets the cues that start inside `range` (see [`starts_in`]): a chunk done again replaces them.
    /// The change is written with the next chunk.
    pub fn remove_cues_in(&mut self, range: (f64, f64)) {
        self.cues.retain(|c| !starts_in(c.start, range));
    }

    /// Forgets the cues and the done ranges inside `ranges` (the text they translate was redone), so that
    /// they are done again. The entry is no longer complete. Written at once.
    pub fn forget_ranges(&mut self, ranges: &[(f64, f64)]) -> Result<()> {
        for &r in ranges {
            self.remove_cues_in(r);
            self.sidecar.covered = subtract(&self.sidecar.covered, r);
        }
        self.sidecar.complete = false;
        self.save()
    }

    /// Everything from 0 to `duration` is covered (or [`Self::mark_complete`] was called).
    pub fn is_complete(&self, duration: f64) -> bool {
        self.sidecar.complete
            || (duration.is_finite()
                && duration > 0.0
                && self
                    .sidecar
                    .covered
                    .first()
                    .is_some_and(|r| r.0 <= GAP_EPS && r.1 >= duration - GAP_EPS)
                && self.sidecar.covered.len() == 1)
    }

    /// How much of a file `duration` long is covered, rounded down: 100 only when the entry is
    /// complete ([`Self::is_complete`]). An unknown duration gives 0 unless it is.
    pub fn percent(&self, duration: f64) -> u8 {
        if self.is_complete(duration) {
            return 100;
        }
        if !(duration.is_finite() && duration > 0.0) {
            return 0;
        }
        // The ranges are merged, so a stretch counts once.
        let seconds: f64 = self
            .sidecar
            .covered
            .iter()
            .map(|&(s, e)| (e.min(duration) - s.max(0.0)).max(0.0))
            .sum();
        (seconds * 100.0 / duration).floor().clamp(0.0, 99.0) as u8
    }

    /// Remembers that the whole file is done; written at once.
    pub fn mark_complete(&mut self) -> Result<()> {
        self.sidecar.complete = true;
        self.save()
    }

    fn save(&self) -> Result<()> {
        write_atomic(&self.srt_path, srt::write(&self.cues).as_bytes())?;
        let json = serde_json::to_vec_pretty(&self.sidecar)
            .map_err(|e| CoreError::Settings(e.to_string()))?;
        write_atomic(&self.json_path, &json)
    }

    /// Bytes used by all generated subtitles.
    pub fn space_used(dir: &Path) -> u64 {
        dir_size(dir)
    }

    /// Deletes all generated subtitles. A missing folder is not an error.
    pub fn remove_all(dir: &Path) -> Result<()> {
        Ok(remove_dir_if_exists(dir)?)
    }
}

/// The cache entry of a translation: the file, the target and the source. For generated subtitles
/// the source is the key of their own entry, so another spoken language or audio track is another
/// translation.
pub fn translation_cache_tag(target: &str, source_tag: &str) -> String {
    format!("tr-{}-{source_tag}", target.to_ascii_lowercase())
}

/// Finds the saved SRT of the translation of `media` into `target` from the source `source_tag` when
/// its cache entry (under `subtitles`) has cues, and whether it covers a file `duration` long. Reads
/// the disk: not for the window thread.
pub fn lookup_translation(
    subtitles: &Path,
    media: &Path,
    target: &str,
    source_tag: &str,
    duration: f64,
) -> Option<(PathBuf, bool)> {
    let key = cache_key_for_file(media, 0, &translation_cache_tag(target, source_tag)).ok()?;
    let cache = SubtitleCache::open(subtitles, &key, media);
    (!cache.cues().is_empty())
        .then(|| (cache.srt_path().to_path_buf(), cache.is_complete(duration)))
}

#[cfg(test)]
mod tests;
