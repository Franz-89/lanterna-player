//! "Mark the intro" for the Swift app: the user marks the opening once, the core fingerprints its sound and
//! finds it in the other episodes of the folder.
//!
//! The logic and the session are the core's (`media::intro`: mark, search, answers kept per file, the workers
//! and their cancelling). This object gives that session to Swift and turns its reports into calls of a Swift
//! observer; the app cancels it when the file changes, a TV takes over or the window closes. Every report
//! carries the number of the run it belongs to, and nothing is reported after a run was cancelled or replaced.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use lanterna_core as lc;
use lanterna_core::media::intro::session::{
    ClearOutcome, DiskScanner, IntroReport, IntroSession, LookupStart,
};
use lanterna_core::media::intro::{
    EpisodeIdentity, Found, IntroError, MAX_MARK_SECONDS, MIN_MARK_SECONDS, MarkInfo,
};
use lanterna_core::subtitles::source::{has_audio, selected_audio_stream};

use crate::speech_ctl::lc_track;
use crate::*;

/// The shortest and longest stretch a user can mark, in seconds.
#[uniffi::export]
pub fn intro_mark_limits() -> Vec<f64> {
    vec![MIN_MARK_SECONDS, MAX_MARK_SECONDS]
}

/// The audio track a mark is made on: its number among the file's own audio streams and its language tag.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IntroAudio {
    pub index: u32,
    pub language: Option<String>,
}

/// The selected audio track of the file when its sound can be fingerprinted (an audio stream of its own is
/// selected); `None` otherwise.
#[uniffi::export]
pub fn intro_audio_track(tracks: Vec<Track>, audio_track: Option<i64>) -> Option<IntroAudio> {
    let tracks: Vec<lc::Track> = tracks.iter().map(lc_track).collect();
    if !has_audio(&tracks) {
        return None;
    }
    let (index, track) = selected_audio_stream(&tracks, audio_track)?;
    Some(IntroAudio {
        index,
        language: track.lang.clone(),
    })
}

/// A token for the content of a file (its path, size and modification time) as the core keys its answers; `None`
/// when the file cannot be read. An answer belongs to the file only while this is unchanged.
#[uniffi::export]
pub fn intro_identity(path: String) -> Option<String> {
    EpisodeIdentity::read(Path::new(&path))
        .ok()
        .map(|episode| format!("{episode:?}"))
}

/// Where an intro lies in an episode, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct IntroFound {
    pub start: f64,
    pub end: f64,
    pub votes: u32,
    /// Only part of the intro matched: the start may be late.
    pub partial: bool,
}

impl From<Found> for IntroFound {
    fn from(f: Found) -> Self {
        IntroFound {
            start: f.start,
            end: f.end,
            votes: f.votes,
            partial: f.partial,
        }
    }
}

/// Why a mark could not be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum IntroFailure {
    /// The stretch is shorter or longer than allowed, or outside the episode.
    BadRange,
    /// The stretch has too little sound to recognise.
    TooQuiet,
    /// The audio could not be read or the mark could not be kept.
    Unreadable,
}

/// Receives what the intro runs do. Implemented in Swift; methods run on a worker thread, so hop to the main
/// thread and check the run number there.
#[uniffi::export(with_foreign)]
pub trait IntroObserver: Send + Sync {
    /// The mark is made and kept; the other episodes are searched next.
    fn marked(&self, run: u64, found: IntroFound);
    fn mark_failed(&self, run: u64, failure: IntroFailure);
    /// One file was searched (or answered from what the core kept). `identity` is what `intro_identity` gives
    /// for that file as it was searched: the answer is only for a file that still has it.
    fn searched(&self, run: u64, path: String, identity: String, found: Option<IntroFound>);
    /// All the other episodes were searched.
    fn scan_done(&self, run: u64, found: u32, total: u32);
    /// The folder has no mark, or the search of the file failed.
    fn no_mark(&self, run: u64);
}

/// Marking and searching for the series of the open file: one marking-and-scanning run and one lookup for the
/// open file at a time.
#[derive(uniffi::Object)]
pub struct SeriesIntro {
    session: IntroSession,
}

#[uniffi::export]
impl SeriesIntro {
    /// `ffmpeg_path` reads the audio (`None`: marking and searching are refused). `data_dir` is where marks and
    /// answers are kept (`None`: the app's data folder).
    #[uniffi::constructor]
    pub fn new(
        ffmpeg_path: Option<String>,
        data_dir: Option<String>,
        observer: Arc<dyn IntroObserver>,
    ) -> Arc<SeriesIntro> {
        let dir = data_dir.filter(|d| !d.is_empty()).map_or_else(
            || {
                lc::speech::default_subtitles_dir()
                    .parent()
                    .map_or_else(|| PathBuf::from("intro"), |p| p.join("intro"))
            },
            PathBuf::from,
        );
        let ffmpeg = ffmpeg_path.filter(|p| !p.is_empty()).map(PathBuf::from);
        Arc::new(SeriesIntro {
            session: IntroSession::new(
                Arc::new(DiskScanner::new(dir, move || ffmpeg.clone())),
                Arc::new(move |report| tell(observer.as_ref(), report)),
            ),
        })
    }

    /// Marks `start..end` (seconds) of the selected audio track of the file at `path`, keeps it for the folder
    /// and searches the other files of the folder. Replaces a run that is going. Returns the run number, `0`
    /// when nothing started (no `ffmpeg`, no thread).
    pub fn mark(
        &self,
        path: String,
        start: f64,
        end: f64,
        audio_index: u32,
        language: Option<String>,
        episode_seconds: f64,
    ) -> u64 {
        let info = MarkInfo {
            audio_index,
            language: language.filter(|l| !l.is_empty()),
            episode_seconds,
        };
        self.session
            .mark_range(Path::new(&path), start, end, info)
            .unwrap_or(0)
    }

    /// Looks up the intro of the file at `path` from the folder's mark, answering from what the core kept when
    /// it can. Returns the run number, `0` when nothing started: no `ffmpeg`, or a marking run is going (it
    /// reports every file of the folder itself).
    pub fn lookup(&self, path: String) -> u64 {
        if self.session.is_scanning() {
            return 0;
        }
        match self.session.lookup(Path::new(&path), false) {
            LookupStart::Started(run) => run,
            _ => 0,
        }
    }

    /// Forgets the mark of the series in `folder` and the answers kept for it, and stops every run. False when
    /// the mark could not be removed (the mark stays and nothing is stopped for good: look the file up again).
    pub fn forget(&self, folder: String) -> bool {
        self.session.clear(Path::new(&folder)) == ClearOutcome::Cleared
    }

    /// Stops every run (the file changes, a TV takes over, the window closes). Nothing more is reported for them.
    pub fn cancel(&self) {
        self.session.stop_all();
    }

    /// Stops the lookup for the open file, not the marking run (a new file of the same folder opened).
    pub fn cancel_lookup(&self) {
        self.session.stop_lookup();
    }

    /// A marking run (which then searches the folder) is going.
    pub fn is_scanning(&self) -> bool {
        self.session.is_scanning()
    }
}

/// Turns what the session reports into the calls of the Swift observer.
fn tell(observer: &dyn IntroObserver, report: IntroReport) {
    match report {
        IntroReport::Marked { run, found, .. } => observer.marked(run, found.into()),
        IntroReport::MarkFailed { run, error } => {
            let failure = match error {
                IntroError::BadRange => IntroFailure::BadRange,
                IntroError::TooQuiet => IntroFailure::TooQuiet,
                _ => IntroFailure::Unreadable,
            };
            observer.mark_failed(run, failure);
        }
        IntroReport::Searched {
            run,
            path,
            episode,
            found,
        } => observer.searched(
            run,
            path.to_string_lossy().into_owned(),
            format!("{episode:?}"),
            found.map(Into::into),
        ),
        IntroReport::ScanDone { run, found, total } => {
            observer.scan_done(run, found as u32, total as u32);
        }
        IntroReport::NoMark { run, .. } => observer.no_mark(run),
    }
}
