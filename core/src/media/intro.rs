//! Finding an intro that has no chapter: the user marks it once in one episode, the audio of that
//! stretch is fingerprinted, and the same sound is looked for in the first minutes of the other
//! episodes of the folder. The decisions are pure and tested on synthetic audio; the ffmpeg pipe
//! and the files on disk are the thin parts around them.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::tracks::pcm;
use crate::cast::controller::{CANCELLED, run_stderr_cancellable};
use crate::common::util::{canonical_media_path, file_identity, fnv1a64, lock, write_atomic};

pub mod fingerprint;
pub mod matching;
pub mod session;

pub use fingerprint::{FPS, Fingerprint};
pub use matching::Found;
pub use session::{
    ClearOutcome, DiskScanner, IntroReport, IntroReporter, IntroScanner, IntroSession, LookupStart,
    MarkRefusal,
};

/// How much of an episode is searched, from its start.
pub const SEARCH_SECONDS: f64 = 900.0;
/// The shortest and longest stretch a user can mark.
pub const MIN_MARK_SECONDS: f64 = 5.0;
pub const MAX_MARK_SECONDS: f64 = 300.0;
/// Audio kept around a mark so the peaks at its edges are the same as in a full run.
const LEAD_SECONDS: f64 = 1.0;
const TAIL_SECONDS: f64 = 2.0;
const TIMEOUT: Duration = Duration::from_secs(300);
const LEGACY_MARK_VERSION: u32 = 1;
const MARK_VERSION: u32 = 2;
const RESULT_VERSION: u32 = 2;
const MARK_BYTES: u64 = 4 * 1024 * 1024;
const RESULT_BYTES: u64 = 1024;
const MIN_HASHES_PER_SECOND: usize = 20;

// Mark changes and result writes share a lock. A worker checks its unique stop token under
// this lock, so it cannot write after Forget or a newer mark prunes its results.
static STORE: Mutex<()> = Mutex::new(());

/// Why a search or a mark failed.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum IntroError {
    #[error("intro search cancelled")]
    Cancelled,
    #[error("the marked stretch must be {MIN_MARK_SECONDS} to {MAX_MARK_SECONDS} seconds long")]
    BadRange,
    #[error("the marked stretch has too little sound to recognise")]
    TooQuiet,
    #[error("cannot read the audio: {0}")]
    Audio(String),
    #[error("the episode changed during the intro search")]
    EpisodeChanged,
    #[error("cannot store the intro: {0}")]
    Store(String),
}

/// The fingerprint of an intro the user marked, as kept for the series (the folder).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IntroMark {
    version: u32,
    /// Stable name of the content: a new mark has a new id.
    pub id: String,
    /// Length of the marked stretch, seconds.
    pub seconds: f64,
    /// Length of the episode it was marked in, seconds.
    pub episode_seconds: f64,
    /// The audio track it was marked on: its language tag (as the file names it) and its number.
    pub language: Option<String>,
    pub audio_index: u32,
    hashes: Vec<u32>,
    times: Vec<u32>,
}

impl IntroMark {
    /// Number of hashes (a mark is about 40 KB).
    pub fn hash_count(&self) -> usize {
        self.hashes.len()
    }

    fn fingerprint(&self) -> Fingerprint {
        Fingerprint {
            hashes: self.hashes.clone(),
            times: self.times.clone(),
        }
    }

    fn valid(&self) -> bool {
        if !matches!(self.version, LEGACY_MARK_VERSION | MARK_VERSION)
            || !(MIN_MARK_SECONDS..=MAX_MARK_SECONDS).contains(&self.seconds)
            || !self.episode_seconds.is_finite()
            || (self.episode_seconds != 0.0 && self.episode_seconds < self.seconds)
            || self.id.len() != 16
            || !self.id.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return false;
        }
        let frames = (self.seconds * FPS).round() as usize;
        self.hashes.len() == self.times.len()
            && (MIN_HASHES_PER_SECOND * self.seconds as usize
                ..=frames * fingerprint::MAX_HASHES_PER_FRAME)
                .contains(&self.hashes.len())
            && self.hashes.iter().all(|&h| h < 1 << 22)
            && self.times.is_sorted()
            && self.times.last().is_some_and(|&t| (t as usize) < frames)
    }

    /// Builds a mark from audio that starts `lead` seconds before the marked stretch and lasts
    /// `seconds` of it.
    fn from_samples(
        samples: &[i16],
        lead: f64,
        seconds: f64,
        info: &MarkInfo,
        stop: &AtomicBool,
    ) -> Result<Self, IntroError> {
        let print = fingerprint::fingerprint(samples, stop).ok_or(IntroError::Cancelled)?;
        let from = (lead * FPS).round() as u32;
        let to = from + (seconds * FPS).round() as u32;
        let print = print.slice(from, to);
        if print.len() < MIN_HASHES_PER_SECOND * seconds as usize {
            return Err(IntroError::TooQuiet);
        }
        let digest: Vec<u8> = print
            .hashes
            .iter()
            .zip(&print.times)
            .flat_map(|(h, t)| h.to_le_bytes().into_iter().chain(t.to_le_bytes()))
            .collect();
        Ok(Self {
            version: MARK_VERSION,
            id: format!("{:016x}", fnv1a64(&digest)),
            seconds,
            episode_seconds: info.episode_seconds,
            language: info.language.clone(),
            audio_index: info.audio_index,
            hashes: print.hashes,
            times: print.times,
        })
    }

    /// Where this mark lies in `samples` (16 kHz mono, from the start of the recording).
    pub fn find_in_samples(
        &self,
        samples: &[i16],
        stop: &AtomicBool,
    ) -> Result<Option<Found>, IntroError> {
        let target = fingerprint::fingerprint(samples, stop).ok_or(IntroError::Cancelled)?;
        Ok(matching::locate(&self.fingerprint(), self.seconds, &target))
    }
}

/// What the player knows about the track a mark is made on.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkInfo {
    pub audio_index: u32,
    pub language: Option<String>,
    pub episode_seconds: f64,
}

/// Reads 16-bit little-endian samples up to `limit` of them.
fn read_samples(input: &mut dyn Read, limit: usize) -> std::io::Result<Vec<i16>> {
    let mut samples = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    let mut carry: Option<u8> = None;
    'read: loop {
        let n = input.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        let mut bytes = &chunk[..n];
        if let Some(low) = carry.take() {
            samples.push(i16::from_le_bytes([low, bytes[0]]));
            bytes = &bytes[1..];
        }
        let pairs = bytes.as_chunks::<2>();
        samples.extend(pairs.0.iter().map(|&p| i16::from_le_bytes(p)));
        carry = pairs.1.first().copied();
        if samples.len() >= limit {
            break 'read;
        }
    }
    samples.truncate(limit);
    Ok(samples)
}

fn decode(
    ffmpeg: &Path,
    media: &Path,
    stream: &str,
    start: f64,
    seconds: f64,
    stop: &Arc<AtomicBool>,
) -> Result<Vec<i16>, IntroError> {
    let limit = (seconds * pcm::SAMPLE_RATE as f64) as usize;
    pcm::PcmRequest {
        ffmpeg,
        media,
        stream,
        start,
        duration: seconds,
        timeout: TIMEOUT,
    }
    .read(stop, move |input| read_samples(input, limit))
    .map_err(|e| {
        if stop.load(Ordering::Relaxed) {
            IntroError::Cancelled
        } else {
            IntroError::Audio(e)
        }
    })
}

/// Marks the stretch `start..end` (seconds) of the selected audio stream of `media`.
pub fn mark_file(
    ffmpeg: &Path,
    media: &Path,
    start: f64,
    end: f64,
    info: &MarkInfo,
    stop: &Arc<AtomicBool>,
) -> Result<IntroMark, IntroError> {
    let seconds = end - start;
    if !(MIN_MARK_SECONDS..=MAX_MARK_SECONDS).contains(&seconds)
        || start < 0.0
        || !info.episode_seconds.is_finite()
        || (info.episode_seconds != 0.0 && end > info.episode_seconds)
    {
        return Err(IntroError::BadRange);
    }
    let from = (start - LEAD_SECONDS).max(0.0);
    let samples = decode(
        ffmpeg,
        media,
        &pcm::stream_selector(info.audio_index, None),
        from,
        start - from + seconds + TAIL_SECONDS,
        stop,
    )?;
    IntroMark::from_samples(&samples, start - from, seconds, info, stop)
}

/// FFmpeg prints the input description before it reports that no output was requested.
fn probe_audio(
    ffmpeg: &Path,
    media: &Path,
    stop: &AtomicBool,
) -> Result<Vec<(u32, Option<String>)>, IntroError> {
    let mut args = ["-nostdin", "-hide_banner", "-v", "info", "-i"]
        .map(OsString::from)
        .to_vec();
    args.push(media.as_os_str().to_owned());
    let description = run_stderr_cancellable(ffmpeg, &args, TIMEOUT, stop).map_err(|error| {
        if error == CANCELLED {
            IntroError::Cancelled
        } else {
            IntroError::Audio(error)
        }
    })?;
    check_stop(stop)?;
    if !description
        .lines()
        .any(|line| line.starts_with("Input #0,"))
    {
        return Err(IntroError::Audio(
            description
                .lines()
                .next()
                .unwrap_or("no input description")
                .into(),
        ));
    }
    Ok(audio_streams(&description))
}

fn audio_streams(description: &str) -> Vec<(u32, Option<String>)> {
    description
        .lines()
        .map(str::trim_start)
        .skip_while(|line| !line.starts_with("Input #0,"))
        .take_while(|line| !line.starts_with("Stream mapping:") && !line.starts_with("Output #"))
        .filter_map(|line| {
            let (stream, _) = line.strip_prefix("Stream #0:")?.split_once(": Audio:")?;
            let digits = stream.bytes().take_while(u8::is_ascii_digit).count();
            let index = stream[..digits].parse().ok()?;
            let language = stream.strip_suffix(')').and_then(|s| s.rsplit_once('('));
            Some((index, language.map(|(_, tag)| tag.to_owned())))
        })
        .collect::<BTreeMap<_, _>>()
        .into_iter()
        .collect()
}

fn stream_candidates(mark: &IntroMark, audio: &[(u32, Option<String>)]) -> Vec<String> {
    if audio.is_empty() {
        let mut candidates = vec![pcm::stream_selector(mark.audio_index, None)];
        if mark.audio_index != 0 {
            candidates.push(pcm::stream_selector(0, None));
        }
        return candidates;
    }
    let indexed = audio.get(mark.audio_index as usize);
    let by_language = mark
        .language
        .as_deref()
        .filter(|l| !l.is_empty())
        .and_then(|language| {
            let matches = |(_, tag): &(u32, Option<String>)| {
                tag.as_deref()
                    .is_some_and(|tag| tag.eq_ignore_ascii_case(language))
            };
            indexed
                .filter(|entry| matches(entry))
                .or_else(|| audio.iter().find(|entry| matches(entry)))
        });
    let mut candidates = Vec::new();
    for (index, _) in [by_language, indexed, audio.first()].into_iter().flatten() {
        if !candidates.contains(index) {
            candidates.push(*index);
        }
    }
    candidates
        .into_iter()
        .map(|index| format!("0:{index}"))
        .collect()
}

/// Looks for the mark in the first [`SEARCH_SECONDS`] of `media`, selecting one stream per attempt.
pub fn search_file(
    ffmpeg: &Path,
    media: &Path,
    mark: &IntroMark,
    stop: &Arc<AtomicBool>,
) -> Result<Option<Found>, IntroError> {
    let audio = if mark.language.as_ref().is_some_and(|l| !l.is_empty()) {
        probe_audio(ffmpeg, media, stop)?
    } else {
        Vec::new()
    };
    search_streams(stream_candidates(mark, &audio), |stream| {
        let samples = decode(ffmpeg, media, stream, 0.0, SEARCH_SECONDS, stop)?;
        let found = mark.find_in_samples(&samples, stop)?.and_then(|mut found| {
            found.end = found
                .end
                .min(samples.len() as f64 / pcm::SAMPLE_RATE as f64);
            (found.end > found.start).then_some(found)
        });
        Ok(found)
    })
}

fn search_streams(
    streams: Vec<String>,
    mut search: impl FnMut(&str) -> Result<Option<Found>, IntroError>,
) -> Result<Option<Found>, IntroError> {
    let mut last = IntroError::Audio("no audio".into());
    let mut searched = false;
    for stream in streams {
        match search(&stream) {
            Ok(Some(found)) => return Ok(Some(found)),
            Ok(None) => searched = true,
            Err(IntroError::Cancelled) => return Err(IntroError::Cancelled),
            Err(e) => last = e,
        }
    }
    if searched { Ok(None) } else { Err(last) }
}

/// The kept answer of one search.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Kept {
    version: u32,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    found: Option<Found>,
}

/// The same episode identity for both disk and in-memory results.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EpisodeIdentity(PathBuf, u64, u128);

impl EpisodeIdentity {
    pub fn read(media: &Path) -> Result<Self, IntroError> {
        let (path, size, mtime) =
            file_identity(media).map_err(|e| IntroError::Audio(e.to_string()))?;
        Ok(Self(path, size, mtime))
    }

    fn verify(&self, media: &Path) -> Result<(), IntroError> {
        if Self::read(media).as_ref() == Ok(self) {
            Ok(())
        } else {
            Err(IntroError::EpisodeChanged)
        }
    }
}

fn result_path(dir: &Path, media: &Path, episode: &EpisodeIdentity, mark: &IntroMark) -> PathBuf {
    let EpisodeIdentity(path, size, mtime) = episode;
    let key = crate::speech::cache::cache_key(path, *size, *mtime, 0, &mark.id);
    results_dir(dir, media.parent().unwrap_or_else(|| Path::new(".")))
        .join(format!("{}{key}.json", result_prefix(mark)))
}

fn read_bounded(path: &Path, max: u64) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(max + 1)
        .read_to_end(&mut data)
        .ok()?;
    (data.len() as u64 <= max).then_some(data)
}

fn valid_result(found: Found, mark: &IntroMark) -> bool {
    if !found.start.is_finite()
        || !found.end.is_finite()
        || found.start < 0.0
        || found.end <= found.start
    {
        return false;
    }
    if found.votes == 0 {
        !found.partial
            && (found.end - found.start - mark.seconds).abs() <= 1.0 / FPS
            && (mark.episode_seconds == 0.0 || found.end <= mark.episode_seconds)
    } else {
        found.end <= SEARCH_SECONDS
            && found.end - found.start <= mark.seconds + matching::START_MARGIN + 2.0 / FPS
    }
}

fn read_result(path: &Path, mark: &IntroMark) -> Option<Option<Found>> {
    let data = read_bounded(path, RESULT_BYTES)?;
    let kept: Kept = serde_json::from_slice(&data).ok()?;
    (kept.version == RESULT_VERSION && kept.found.is_none_or(|found| valid_result(found, mark)))
        .then_some(kept.found)
}

fn legacy_marked_range(dir: &Path, episode: &EpisodeIdentity, mark: &IntroMark) -> Option<Found> {
    if mark.version != LEGACY_MARK_VERSION {
        return None;
    }
    // The source episode's exact range needs no matching. Other flat results use a different
    // stream selection and end margin and must be searched again.
    let EpisodeIdentity(path, size, mtime) = episode;
    let tag = format!("intro-{}", mark.id);
    let key = crate::speech::cache::cache_key(path, *size, *mtime, 0, &tag);
    let data = read_bounded(
        &dir.join("results").join(format!("{key}.json")),
        RESULT_BYTES,
    )?;
    let kept: Kept = serde_json::from_slice(&data).ok()?;
    kept.found
        .filter(|&found| kept.version == 1 && found.votes == 0 && valid_result(found, mark))
}

fn keep_result(path: &Path, found: Option<Found>) {
    if let Ok(data) = serde_json::to_vec(&Kept {
        version: RESULT_VERSION,
        found,
    }) {
        let _ = write_atomic(path, &data);
    }
}

/// The files to search after `current` was marked: the ones that follow it first, then the ones
/// before it, each in folder order. `current` itself is left out.
pub fn search_order(items: &[PathBuf], current: &Path) -> Vec<PathBuf> {
    let at = items.iter().position(|p| p == current);
    let (before, after) = match at {
        Some(i) => (&items[..i], &items[i + 1..]),
        None => (&items[..0], items),
    };
    after.iter().chain(before).cloned().collect()
}

/// Reads the cached answer or searches and keeps it under the identity captured before decoding.
pub fn search_cached(
    dir: &Path,
    ffmpeg: &Path,
    media: &Path,
    mark: &IntroMark,
    stop: &Arc<AtomicBool>,
) -> Result<(EpisodeIdentity, Option<Found>), IntroError> {
    search_and_keep(dir, media, mark, stop, || {
        search_file(ffmpeg, media, mark, stop)
    })
}

fn search_and_keep(
    dir: &Path,
    media: &Path,
    mark: &IntroMark,
    stop: &AtomicBool,
    search: impl FnOnce() -> Result<Option<Found>, IntroError>,
) -> Result<(EpisodeIdentity, Option<Found>), IntroError> {
    check_stop(stop)?;
    let episode = EpisodeIdentity::read(media)?;
    let path = result_path(dir, media, &episode, mark);
    if let Some(found) = read_result(&path, mark) {
        episode.verify(media)?;
        return Ok((episode, found));
    }
    let found = match legacy_marked_range(dir, &episode, mark) {
        Some(found) => Some(found),
        None => search()?,
    };
    let _store = lock(&STORE);
    check_stop(stop)?;
    episode.verify(media)?;
    keep_result(&path, found);
    Ok((episode, found))
}

fn check_stop(stop: &AtomicBool) -> Result<(), IntroError> {
    if stop.load(Ordering::SeqCst) {
        Err(IntroError::Cancelled)
    } else {
        Ok(())
    }
}

fn folder_key(folder: &Path) -> String {
    let folder = canonical_media_path(folder).unwrap_or_else(|_| folder.to_path_buf());
    let text = folder.to_string_lossy();
    #[cfg(windows)]
    let text = text.to_lowercase();
    format!("{:016x}", fnv1a64(text.as_bytes()))
}

fn mark_path(dir: &Path, folder: &Path) -> PathBuf {
    dir.join("marks")
        .join(format!("{}.json", folder_key(folder)))
}

fn results_dir(dir: &Path, folder: &Path) -> PathBuf {
    dir.join("results").join(folder_key(folder))
}

fn result_prefix(mark: &IntroMark) -> String {
    format!("{:016x}-", fnv1a64(mark.id.as_bytes()))
}

fn prune_results(dir: &Path, folder: &Path, keep: Option<&IntroMark>) {
    let keep = keep.map(result_prefix);
    let results = results_dir(dir, folder);
    let entries = match std::fs::read_dir(&results) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(e) => {
            log::warn!("intro: cannot list results for {}: {e}", folder.display());
            return;
        }
    };
    for entry in entries {
        let result = entry.and_then(|entry| {
            let path = entry.path();
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && name.ends_with(".json")
                && keep.as_ref().is_none_or(|prefix| !name.starts_with(prefix))
            {
                std::fs::remove_file(path)?;
            }
            Ok(())
        });
        if let Err(e) = result {
            log::warn!("intro: cannot prune results for {}: {e}", folder.display());
        }
    }
    if let Err(e) = std::fs::remove_dir(&results)
        && !matches!(
            e.kind(),
            io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::NotFound
        )
    {
        log::warn!(
            "intro: cannot remove results directory for {}: {e}",
            folder.display()
        );
    }
}

/// The mark kept for the series in `folder`.
pub fn load_mark(dir: &Path, folder: &Path) -> Option<IntroMark> {
    let data = read_bounded(&mark_path(dir, folder), MARK_BYTES)?;
    let mark: IntroMark = serde_json::from_slice(&data).ok()?;
    mark.valid().then_some(mark)
}

/// Commits a mark and its source episode's exact range together under the store lock.
pub fn save_mark(
    dir: &Path,
    media: &Path,
    episode: &EpisodeIdentity,
    mark: &IntroMark,
    found: Found,
    stop: &AtomicBool,
) -> Result<(), IntroError> {
    let folder = media.parent().unwrap_or_else(|| Path::new("."));
    let data = serde_json::to_vec(mark).map_err(|e| IntroError::Store(e.to_string()))?;
    let path = mark_path(dir, folder);
    let result = result_path(dir, media, episode, mark);
    let _store = lock(&STORE);
    check_stop(stop)?;
    episode.verify(media)?;
    write_atomic(&path, &data).map_err(|e| IntroError::Store(e.to_string()))?;
    keep_result(&result, Some(found));
    prune_results(dir, folder, Some(mark));
    Ok(())
}

/// Forgets the mark of the series in `folder`. Result cleanup can run independently.
pub fn clear_mark(dir: &Path, folder: &Path) -> Result<(), IntroError> {
    let path = mark_path(dir, folder);
    let _store = lock(&STORE);
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(IntroError::Store(e.to_string())),
    }
}

/// Prunes forgotten results off the UI thread, preserving any mark saved in the meantime.
pub fn prune_cached_results(dir: &Path, folder: &Path) {
    let _store = lock(&STORE);
    let mark = load_mark(dir, folder);
    prune_results(dir, folder, mark.as_ref());
}

#[cfg(test)]
mod tests;
