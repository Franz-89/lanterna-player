use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;
use std::time::Duration;

use thiserror::Error;

use crate::video360::projection::read_at;

use super::{matroska, mp4};

/// Largest single index box or `Cues` element read into memory (32 MiB).
pub(super) const MAX_INDEX_BOX_BYTES: u64 = 32 * 1024 * 1024;
/// Largest small metadata box (`Tracks`, `Info`, `SeekHead`, `elst`, `sidx`) read into memory (1 MiB).
pub(super) const MAX_SMALL_BOX_BYTES: u64 = 1024 * 1024;
/// Maximum number of keyframes stored in an index.
pub(super) const MAX_KEYFRAMES: usize = 1_000_000;

/// Presentation timestamps of the main video track's keyframes, read without decoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyframeIndex {
    /// Sorted, deduplicated keyframe presentation times.
    pub keyframes: Vec<Duration>,
    /// Container or main video track duration, when declared by the container.
    pub duration: Option<Duration>,
    /// RFC 6381 codec string of the main video track from container configuration (`avcC`,
    /// `hvcC`, or Matroska `CodecPrivate`), when available and unambiguous.
    pub video_codec: Option<String>,
    /// RFC 6381 codec strings for the container's audio tracks in track order, from `esds`,
    /// Matroska `CodecPrivate`, or exact unparameterized tags.
    pub audio_codecs: Vec<Option<String>>,
}

/// Reason a file's keyframe index could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum IndexError {
    #[error("cannot open file: {0}")]
    Io(String),
    #[error("unsupported container")]
    UnsupportedContainer,
    #[error("no keyframe index available")]
    NoIndex,
}

/// Reads the main video track's keyframe index from `path` without decoding frames.
pub fn read_keyframes(path: &Path) -> Result<KeyframeIndex, IndexError> {
    let mut file = File::open(path).map_err(|e| IndexError::Io(e.to_string()))?;
    let len = file
        .metadata()
        .map_err(|e| IndexError::Io(e.to_string()))?
        .len();
    read_keyframes_reader(&mut file, len)
}

/// [`read_keyframes`] over any seekable source of `len` bytes; container is detected by magic bytes.
pub fn read_keyframes_reader<R: Read + Seek>(
    reader: &mut R,
    len: u64,
) -> Result<KeyframeIndex, IndexError> {
    let head = read_at(reader, 0, 12, len).ok_or(IndexError::UnsupportedContainer)?;
    if head[..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        matroska::read_matroska_keyframes(reader, len)
    } else if matches!(
        &head[4..8],
        b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip" | b"pnot" | b"styp"
    ) {
        mp4::read_mp4_keyframes(reader, len)
    } else {
        Err(IndexError::UnsupportedContainer)
    }
}

/// Converts `ticks / timescale` to `Duration` rounded to the nearest nanosecond, using checked
/// arithmetic.
pub(super) fn ticks_to_duration(ticks: u128, timescale: u32) -> Option<Duration> {
    if timescale == 0 {
        return None;
    }
    let ts = u128::from(timescale);
    let secs = ticks / ts;
    let rem = ticks % ts;
    let nanos = ((rem * 1_000_000_000 + ts / 2) / ts) as u64;
    let extra_secs = nanos / 1_000_000_000;
    let subsec_nanos = (nanos % 1_000_000_000) as u32;
    let total_secs = u64::try_from(secs).ok()?.checked_add(extra_secs)?;
    Some(Duration::new(total_secs, subsec_nanos))
}

/// Sorts and deduplicates keyframes while keeping the index non-empty.
pub(super) fn finish_keyframes(
    mut keyframes: Vec<Duration>,
    duration: Option<Duration>,
    video_codec: Option<String>,
    audio_codecs: Vec<Option<String>>,
) -> Result<KeyframeIndex, IndexError> {
    if keyframes.is_empty() {
        return Err(IndexError::NoIndex);
    }
    keyframes.sort_unstable();
    keyframes.dedup();
    Ok(KeyframeIndex {
        keyframes,
        duration: duration.filter(|d| !d.is_zero()),
        video_codec,
        audio_codecs,
    })
}
