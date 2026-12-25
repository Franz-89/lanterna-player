//! Align a text subtitle to speech in the selected audio stream.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::common::util::write_atomic;
use crate::speech::cache::cache_key_for_file;
use crate::speech::source::{self, TrackSource};
use crate::speech::srt;

mod alignment;
mod runner;
use super::pcm;

pub use runner::{
    RunId, StartError, SyncApplied, SyncEvent, SyncFacts, SyncFailure, SyncHost, SyncJob,
    SyncOutcome, SyncReady, SyncRunner, can_sync_subtitles,
};

const TIMEOUT: Duration = Duration::from_secs(600);
const MAX_TIMELINE: f64 = 12.0 * 3600.0;
const FRAME_MS: usize = 30;
const FRAME_SAMPLES: usize = 16 * FRAME_MS;

/// A snapshot of the source and selected audio. Constructed by the player before starting a worker.
#[derive(Debug, Clone)]
pub struct SyncRequest {
    pub(crate) generation: u64,
    pub(crate) subtitle_id: i64,
    pub(crate) audio_id: i64,
    pub(crate) media: PathBuf,
    pub(crate) source: TrackSource,
    pub(crate) duration: f64,
    pub(crate) audio_index: u32,
    pub(crate) audio_ff_index: Option<i64>,
    pub(crate) loses_styling: bool,
    pub(crate) cache: PathBuf,
}

/// Representative correction at the midpoint of the subtitle's cues. Positive is later.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Correction {
    pub shift_ms: i64,
    pub variable: bool,
    pub ratio: f64,
}

/// The cache file is only published after a plausible result.
#[derive(Debug, Clone)]
pub struct Synced {
    pub(crate) file: PathBuf,
    pub correction: Correction,
    pub loses_styling: bool,
}

#[derive(Debug, Clone, Copy, thiserror::Error, PartialEq, Eq)]
pub enum Refusal {
    #[error("not enough usable speech")]
    NoSpeech,
    #[error("subtitle timing falls outside the video or has too few cues")]
    CueRange,
    #[error("speech does not reliably match the subtitle timing")]
    PoorMatch,
    #[error("the selected tracks are unavailable or have changed")]
    TracksChanged,
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum SyncError {
    #[error("subtitle synchronization cancelled")]
    Cancelled,
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error("cannot synchronize subtitles: {0}")]
    Failed(String),
}

pub type Progress = Arc<dyn Fn(u8) + Send + Sync>;

/// Steps the progress is reported in: 2 below 20 and 5 above.
fn progress_step(percent: u8) -> u8 {
    if percent < 20 {
        percent / 2 * 2
    } else {
        percent / 5 * 5
    }
}

/// The progress callback an app gives a run: `report` hears each step once, never going back, and
/// nothing once `stop` is set.
pub fn stepped_progress(
    stop: &Arc<AtomicBool>,
    report: impl Fn(u8) + Send + Sync + 'static,
) -> Progress {
    let stop = Arc::clone(stop);
    let last = AtomicU8::new(0);
    Arc::new(move |percent| {
        let percent = progress_step(percent);
        if !stop.load(Ordering::Relaxed) && percent > last.fetch_max(percent, Ordering::Relaxed) {
            report(percent);
        }
    })
}

/// Runs `work` on a thread of its own and hands its result to `done` there. A panic in `work`
/// reaches `done` as an error instead of ending the thread unheard. An error is returned when the
/// thread cannot start; `done` is not called then.
pub fn spawn_worker<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, SyncError> + Send + 'static,
    done: impl FnOnce(Result<T, SyncError>) + Send + 'static,
) -> Result<(), SyncError> {
    std::thread::Builder::new()
        .name("lanterna-subtitle-sync".into())
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                .unwrap_or_else(|_| Err(SyncError::Failed("worker panicked".into())));
            done(result);
        })
        .map(drop)
        .map_err(|e| SyncError::Failed(e.to_string()))
}

impl SyncRequest {
    /// Blocks on ffmpeg and alignment. The callback runs on worker threads and receives 0–100.
    pub fn run(
        &self,
        ffmpeg: &Path,
        stop: &Arc<AtomicBool>,
        progress: &Progress,
    ) -> Result<Synced, SyncError> {
        check_stop(stop)?;
        let tag = || match &self.source {
            TrackSource::Embedded { ff_index } => format!("embedded-{ff_index}"),
            TrackSource::Srt(path) | TrackSource::Convert(path) => source::external_file_tag(path),
        };
        let cache_key = || {
            cache_key_for_file(
                &self.media,
                i64::from(self.audio_index),
                &format!("sync-2-{:?}-{}", self.audio_ff_index, tag()),
            )
            .map_err(|e| SyncError::Failed(e.to_string()))
        };
        let key = cache_key()?;
        let file = self.cache.join(format!("{key}.srt"));
        let meta = file.with_extension("json");
        if file.is_file()
            && let Ok(data) = std::fs::read(&meta)
            && let Ok(correction) = serde_json::from_slice(&data)
        {
            progress(100);
            return Ok(Synced {
                file,
                correction,
                loses_styling: self.loses_styling,
            });
        }
        let report = {
            let progress = Arc::clone(progress);
            let duration = self.duration;
            move |seconds: f64| {
                if duration > 0.0 {
                    progress((19.0 * seconds / duration).clamp(0.0, 19.0) as u8);
                }
            }
        };
        let mut cues = source::load_cues_reporting(
            ffmpeg,
            &self.media,
            &self.source,
            TIMEOUT,
            stop,
            Some(Box::new(report)),
        )
        .map_err(|e| process_error(e, stop))?;
        progress(20);
        cues.sort_by(|a, b| a.start.total_cmp(&b.start));
        let (start, end) = alignment::audio_window(&cues, self.duration)?;
        let speech = self.read_speech(ffmpeg, start, end, stop, progress)?;
        let (cues, correction) =
            alignment::align(&cues, &speech, start, self.duration, stop, progress)?;
        check_stop(stop)?;
        if cache_key()? != key {
            return Err(SyncError::Failed("the media or subtitle changed".into()));
        }
        let save = || -> crate::Result<()> {
            let data = serde_json::to_vec(&correction)
                .map_err(|e| crate::CoreError::Settings(e.to_string()))?;
            write_atomic(&file, srt::write(&cues).as_bytes())?;
            write_atomic(&meta, &data)
        };
        save().map_err(|e| SyncError::Failed(e.to_string()))?;
        progress(100);
        Ok(Synced {
            file,
            correction,
            loses_styling: self.loses_styling,
        })
    }

    fn read_speech(
        &self,
        ffmpeg: &Path,
        start: f64,
        end: f64,
        stop: &Arc<AtomicBool>,
        progress: &Progress,
    ) -> Result<Vec<(f64, f64)>, SyncError> {
        let duration = end - start;
        let stream = pcm::stream_selector(self.audio_index, self.audio_ff_index);
        log::debug!("subtitle sync: decoding stream {stream}, audio window {start:.3}–{end:.3} s");
        let cancelled = Arc::clone(stop);
        let progress = Arc::clone(progress);
        pcm::PcmRequest {
            ffmpeg,
            media: &self.media,
            stream: &stream,
            start,
            duration,
            timeout: TIMEOUT,
        }
        .read(stop, move |pcm| {
            voice_spans(pcm, duration, &cancelled, &progress)
        })
        .map_err(|e| process_error(e, stop))
    }
}

fn process_error(error: String, stop: &AtomicBool) -> SyncError {
    if stop.load(Ordering::Relaxed) {
        SyncError::Cancelled
    } else {
        SyncError::Failed(error)
    }
}

fn check_stop(stop: &AtomicBool) -> Result<(), SyncError> {
    if stop.load(Ordering::Relaxed) {
        Err(SyncError::Cancelled)
    } else {
        Ok(())
    }
}

/// Voice spans relative to the seek point. PCM is consumed one frame at a time.
fn voice_spans(
    mut pcm: impl Read,
    duration: f64,
    stop: &AtomicBool,
    progress: &Progress,
) -> io::Result<Vec<(f64, f64)>> {
    use webrtc_vad::{SampleRate, Vad, VadMode};

    let mut vad = Vad::new_with_rate_and_mode(SampleRate::Rate16kHz, VadMode::Aggressive);
    let mut spans = Vec::new();
    let mut bytes = [0; FRAME_SAMPLES * 2];
    let mut samples = [0; FRAME_SAMPLES];
    let mut start = None;
    let mut frame = 0;
    let mut last_progress = 20;
    while !stop.load(Ordering::Relaxed) {
        match pcm.read_exact(&mut bytes) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e),
        }
        for (sample, &pair) in samples.iter_mut().zip(bytes.as_chunks::<2>().0) {
            *sample = i16::from_le_bytes(pair);
        }
        let time = frame_time(frame);
        if vad.is_voice_segment(&samples).unwrap_or(false) {
            start.get_or_insert(time);
        } else if let Some(start) = start.take() {
            spans.push((start, time));
        }
        frame += 1;
        let percent = 20 + (50.0 * time / duration).clamp(0.0, 50.0) as u8;
        if percent != last_progress {
            last_progress = percent;
            progress(percent);
        }
    }
    if let Some(start) = start {
        spans.push((start, frame_time(frame)));
    }
    Ok(spans)
}

fn frame_time(frame: usize) -> f64 {
    (frame * FRAME_MS) as f64 / 1000.0
}

#[cfg(test)]
mod tests;
