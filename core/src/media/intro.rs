//! Finding an intro that has no chapter: the user marks it once in one episode, the audio of that
//! stretch is fingerprinted, and the same sound is looked for in the first minutes of the other
//! episodes of the folder. The decisions are pure and tested on synthetic audio; the ffmpeg pipe
//! and the files on disk are the thin parts around them.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::tracks::pcm;
use crate::common::util::{canonical_media_path, file_identity, fnv1a64, write_atomic};

pub mod fingerprint;
pub mod matching;

pub use fingerprint::{FPS, Fingerprint};
pub use matching::Found;

/// How much of an episode is searched, from its start.
pub const SEARCH_SECONDS: f64 = 900.0;
/// The shortest and longest stretch a user can mark.
pub const MIN_MARK_SECONDS: f64 = 5.0;
pub const MAX_MARK_SECONDS: f64 = 300.0;
/// Audio kept around a mark so the peaks at its edges are the same as in a full run.
const LEAD_SECONDS: f64 = 1.0;
const TAIL_SECONDS: f64 = 2.0;
const TIMEOUT: Duration = Duration::from_secs(300);
const MARK_VERSION: u32 = 1;
const RESULT_VERSION: u32 = 1;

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
        if print.len() < 20 * seconds as usize {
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
    if !(MIN_MARK_SECONDS..=MAX_MARK_SECONDS).contains(&seconds) || start < 0.0 {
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

/// Looks for the mark in the first [`SEARCH_SECONDS`] of `media`. The track is the one named like
/// the marked one (by language), else the same number, else the first.
pub fn search_file(
    ffmpeg: &Path,
    media: &Path,
    mark: &IntroMark,
    stop: &Arc<AtomicBool>,
) -> Result<Option<Found>, IntroError> {
    let mut streams: Vec<String> = Vec::new();
    match mark.language.as_deref().filter(|l| !l.is_empty()) {
        Some(language) => streams.push(format!("0:a:m:language:{language}")),
        None if mark.audio_index > 0 => streams.push(pcm::stream_selector(mark.audio_index, None)),
        None => {}
    }
    streams.push(pcm::stream_selector(0, None));
    let mut last = IntroError::Audio("no audio".into());
    for stream in streams {
        match decode(ffmpeg, media, &stream, 0.0, SEARCH_SECONDS, stop) {
            Ok(samples) => return mark.find_in_samples(&samples, stop),
            Err(IntroError::Cancelled) => return Err(IntroError::Cancelled),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// The kept answer of one search.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Kept {
    version: u32,
    found: Option<Found>,
}

fn result_path(dir: &Path, media: &Path, mark: &IntroMark) -> Option<PathBuf> {
    let (path, size, mtime) = file_identity(media).ok()?;
    let key = crate::speech::cache::cache_key(&path, size, mtime, 0, &format!("intro-{}", mark.id));
    Some(dir.join("results").join(format!("{key}.json")))
}

/// The kept answer for `media` and `mark`: `Some(None)` means "searched, no intro".
pub fn cached_result(dir: &Path, media: &Path, mark: &IntroMark) -> Option<Option<Found>> {
    let data = std::fs::read(result_path(dir, media, mark)?).ok()?;
    let kept: Kept = serde_json::from_slice(&data).ok()?;
    (kept.version == RESULT_VERSION).then_some(kept.found)
}

fn keep_result(dir: &Path, media: &Path, mark: &IntroMark, found: Option<Found>) {
    if let Some(path) = result_path(dir, media, mark)
        && let Ok(data) = serde_json::to_vec(&Kept {
            version: RESULT_VERSION,
            found,
        })
    {
        let _ = write_atomic(&path, &data);
    }
}

/// Keeps the answer for the episode the mark was made in: the stretch the user marked.
pub fn remember_marked(dir: &Path, media: &Path, mark: &IntroMark, start: f64, end: f64) {
    let found = Found {
        start,
        end,
        votes: 0,
        partial: false,
    };
    keep_result(dir, media, mark, Some(found));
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

/// [`cached_result`], else a search whose answer is kept.
pub fn search_cached(
    dir: &Path,
    ffmpeg: &Path,
    media: &Path,
    mark: &IntroMark,
    stop: &Arc<AtomicBool>,
) -> Result<Option<Found>, IntroError> {
    if let Some(found) = cached_result(dir, media, mark) {
        return Ok(found);
    }
    let found = search_file(ffmpeg, media, mark, stop)?;
    keep_result(dir, media, mark, found);
    Ok(found)
}

fn mark_path(dir: &Path, folder: &Path) -> PathBuf {
    let folder = canonical_media_path(folder).unwrap_or_else(|_| folder.to_path_buf());
    let text = folder.to_string_lossy();
    #[cfg(windows)]
    let text = text.to_lowercase();
    dir.join("marks")
        .join(format!("{:016x}.json", fnv1a64(text.as_bytes())))
}

/// The mark kept for the series in `folder`.
pub fn load_mark(dir: &Path, folder: &Path) -> Option<IntroMark> {
    let data = std::fs::read(mark_path(dir, folder)).ok()?;
    let mark: IntroMark = serde_json::from_slice(&data).ok()?;
    (mark.version == MARK_VERSION && mark.hashes.len() == mark.times.len()).then_some(mark)
}

pub fn save_mark(dir: &Path, folder: &Path, mark: &IntroMark) -> Result<(), IntroError> {
    let data = serde_json::to_vec(mark).map_err(|e| IntroError::Store(e.to_string()))?;
    write_atomic(&mark_path(dir, folder), &data).map_err(|e| IntroError::Store(e.to_string()))
}

/// Forgets the mark of the series in `folder` (the kept answers become unreachable).
pub fn clear_mark(dir: &Path, folder: &Path) {
    let _ = std::fs::remove_file(mark_path(dir, folder));
}

#[cfg(test)]
mod tests;
