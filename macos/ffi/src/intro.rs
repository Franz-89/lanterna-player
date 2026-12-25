//! The intro found by sound, for the Swift app: the open file as the search needs it, the session that
//! marks and searches (the core's `IntroSession`), and the reports of its worker threads.
//!
//! A worker thread cannot call the series session. Its reports wait in a queue inside [`SeriesSession`];
//! the foreign [`SeriesObserver`] says that some wait, and Swift, on the main thread, calls `intro_reports`,
//! which hands them to the core one by one and returns the effects.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use lanterna_core as lc;
use lanterna_core::media::intro::session::{DiskScanner, IntroSession};
use lanterna_core::media::series_session::{Facts, IntroFile, MarkAudio};
use lanterna_core::subtitles::source::{has_audio, selected_audio_stream};

use crate::speech_ctl::lc_track;
use crate::sync::lock_unpoisoned;
use crate::*;

/// The open file as the intro search sees it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct IntroInput {
    pub path: String,
    pub duration: f64,
    pub tracks: Vec<Track>,
    /// The audio track the player has selected for this file; `None` until it reports it.
    pub audio_track: Option<i64>,
    /// The file has series features (its profile).
    pub series_profile: bool,
    /// A low-resolution preview of an Insta360 file.
    pub insta360_preview: bool,
}

impl IntroInput {
    /// The file when its sound can be fingerprinted: a local video with sound of its own, not a preview.
    pub(crate) fn core(&self) -> Option<IntroFile> {
        let path = Path::new(&self.path);
        let tracks: Vec<lc::Track> = self.tracks.iter().map(lc_track).collect();
        let fits = path.is_absolute()
            && self.series_profile
            && !self.insta360_preview
            && has_audio(&tracks);
        fits.then(|| IntroFile {
            path: path.to_path_buf(),
            duration: self.duration,
            audio: selected_audio_stream(&tracks, self.audio_track).map(|(index, track)| {
                MarkAudio {
                    index,
                    language: track.lang.clone(),
                }
            }),
        })
    }
}

fn core_file(file: Option<&IntroInput>) -> Option<IntroFile> {
    file.and_then(IntroInput::core)
}

#[uniffi::export]
impl SeriesSession {
    /// Gives this window what searches and keeps the marks, once, before the first file. `ffmpeg_path` reads
    /// the audio (`None`: marking and searching are refused). `data_dir` is where marks and answers are kept
    /// (`None`: the app's data folder). A second call changes nothing.
    pub fn attach_intro(&self, ffmpeg_path: Option<String>, data_dir: Option<String>) {
        if self.attached.swap(true, Ordering::SeqCst) {
            return;
        }
        let dir = data_dir.filter(|d| !d.is_empty()).map_or_else(
            || {
                lc::speech::default_subtitles_dir()
                    .parent()
                    .map_or_else(|| PathBuf::from("intro"), |p| p.join("intro"))
            },
            PathBuf::from,
        );
        let ffmpeg = ffmpeg_path.filter(|p| !p.is_empty()).map(PathBuf::from);
        let queue = Arc::clone(&self.reports);
        let observer = Arc::clone(&self.observer);
        let session = IntroSession::new(
            Arc::new(DiskScanner::new(dir, move || ffmpeg.clone())),
            Arc::new(move |report| {
                lock_unpoisoned(&queue).push_back(report);
                observer.reports_waiting();
            }),
        );
        lock_unpoisoned(&self.inner).attach_intro(session);
    }

    /// Every search stops and what was learnt for the folder is dropped: the window closes, the app quits.
    pub fn close_intro(&self) {
        lock_unpoisoned(&self.inner).close_intro();
    }

    /// The open file still waits for its lookup (its audio track is known only after it loaded).
    pub fn intro_wanted(&self) -> bool {
        lock_unpoisoned(&self.inner).intro_wanted()
    }

    /// The playback state or the tracks changed.
    pub fn intro_state_changed(&self, file: Option<IntroInput>, facts: SeriesFacts) {
        let file = core_file(file.as_ref());
        lock_unpoisoned(&self.inner).intro_state_changed(file.as_ref(), &facts.into());
    }

    /// What the "Series intro" menu shows.
    pub fn intro_menu(&self, file: Option<IntroInput>, facts: SeriesFacts) -> IntroMenuState {
        let file = core_file(file.as_ref());
        let menu = lock_unpoisoned(&self.inner).intro_menu(file.as_ref(), &facts.into());
        IntroMenuState {
            can_mark: menu.can_mark,
            start_at: menu.start_at,
            has_mark: menu.has_mark,
        }
    }

    /// The mark key: the first press marks where the intro starts, the second where it ends. `position` is
    /// where the user is watching.
    pub fn mark_intro(
        &self,
        file: Option<IntroInput>,
        position: f64,
        facts: SeriesFacts,
    ) -> Vec<SeriesEffect> {
        let file = core_file(file.as_ref());
        self.run(|s| s.mark_intro(file.as_ref(), position, &facts.into()))
    }

    pub fn mark_intro_start(
        &self,
        file: Option<IntroInput>,
        position: f64,
        facts: SeriesFacts,
    ) -> Vec<SeriesEffect> {
        let file = core_file(file.as_ref());
        self.run(|s| s.mark_intro_start(file.as_ref(), position, &facts.into()))
    }

    pub fn mark_intro_end(
        &self,
        file: Option<IntroInput>,
        position: f64,
        facts: SeriesFacts,
    ) -> Vec<SeriesEffect> {
        let file = core_file(file.as_ref());
        self.run(|s| s.mark_intro_end(file.as_ref(), position, &facts.into()))
    }

    /// Forgets the mark of the series, the answers kept for it and the intro offered now.
    pub fn clear_intro(&self, file: Option<IntroInput>, facts: SeriesFacts) -> Vec<SeriesEffect> {
        let file = core_file(file.as_ref());
        self.run(|s| s.clear_intro(file.as_ref(), &facts.into()))
    }

    /// Hands the waiting reports of the intro search to the core, in order. Main thread, after
    /// `reports_waiting`.
    pub fn intro_reports(&self, file: Option<IntroInput>, facts: SeriesFacts) -> Vec<SeriesEffect> {
        let waiting: Vec<_> = lock_unpoisoned(&self.reports).drain(..).collect();
        if waiting.is_empty() {
            return Vec::new();
        }
        let file = core_file(file.as_ref());
        let facts: Facts = facts.into();
        self.run(|s| {
            waiting
                .into_iter()
                .flat_map(|report| s.intro_reported(report, file.as_ref(), &facts))
                .collect()
        })
    }
}
