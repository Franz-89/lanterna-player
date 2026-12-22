//! "Mark the intro" for the Swift app: the user marks the opening once, the core fingerprints its sound and
//! finds it in the other episodes of the folder.
//!
//! The logic is the core's (`media::intro`: mark, search, answers kept per file). This object runs it on
//! threads of its own (reading audio takes seconds to minutes) and reports to a Swift observer; the app cancels
//! it when the file changes, a TV takes over or the window closes. Every report carries the number of the run it
//! belongs to, and nothing is reported after a run was cancelled or replaced.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use lanterna_core as lc;
use lanterna_core::library::playlist::FolderPlaylist;
use lanterna_core::media::intro::{
    self, EpisodeIdentity, Found, IntroError, MAX_MARK_SECONDS, MIN_MARK_SECONDS, MarkInfo,
};
use lanterna_core::speech::source::{has_audio, selected_audio_stream};

use crate::speech_ctl::lc_track;
use crate::sync::lock_unpoisoned;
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
    EpisodeIdentity::read(std::path::Path::new(&path))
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

#[derive(Clone)]
struct Run {
    id: u64,
    stop: Arc<AtomicBool>,
}

/// Marking and searching for the series of the open file: one marking-and-scanning run and one lookup for the
/// open file at a time.
#[derive(uniffi::Object)]
pub struct SeriesIntro {
    dir: PathBuf,
    ffmpeg: Option<PathBuf>,
    observer: Arc<dyn IntroObserver>,
    next_run: AtomicU64,
    scan: Mutex<Option<Run>>,
    lookup: Mutex<Option<Run>>,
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
        Arc::new(SeriesIntro {
            dir: data_dir.filter(|d| !d.is_empty()).map_or_else(
                || {
                    lc::speech::default_subtitles_dir()
                        .parent()
                        .map_or_else(|| PathBuf::from("intro"), |p| p.join("intro"))
                },
                PathBuf::from,
            ),
            ffmpeg: ffmpeg_path
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .filter(|p| p.is_file()),
            observer,
            next_run: AtomicU64::new(1),
            scan: Mutex::new(None),
            lookup: Mutex::new(None),
        })
    }

    /// Marks `start..end` (seconds) of the selected audio track of the file at `path`, keeps it for the folder
    /// and searches the other files of the folder. Replaces a run that is going. Returns the run number, `0`
    /// when nothing started (no `ffmpeg`, no thread).
    pub fn mark(
        self: Arc<Self>,
        path: String,
        start: f64,
        end: f64,
        audio_index: u32,
        language: Option<String>,
        episode_seconds: f64,
    ) -> u64 {
        let Some(ffmpeg) = self.ffmpeg.clone() else {
            return 0;
        };
        self.cancel();
        let run = self.new_run();
        let id = run.id;
        *lock_unpoisoned(&self.scan) = Some(run.clone());
        let job = Scan {
            observer: Arc::clone(&self.observer),
            dir: self.dir.clone(),
            ffmpeg,
            path: PathBuf::from(path),
            range: (start, end),
            info: MarkInfo {
                audio_index,
                language: language.filter(|l| !l.is_empty()),
                episode_seconds,
            },
            run: run.clone(),
            owner: Arc::clone(&self),
        };
        let me = Arc::clone(&self);
        let spawned = std::thread::Builder::new()
            .name("lanterna-intro-scan".into())
            .spawn(move || {
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.run())).is_err() {
                    log::warn!("intro: the marking run panicked");
                    if !run.stop.load(Ordering::SeqCst) {
                        me.release(&me.scan, &run);
                        me.observer.mark_failed(id, IntroFailure::Unreadable);
                    }
                }
                me.release(&me.scan, &run);
            });
        if let Err(e) = spawned {
            log::warn!("intro: cannot start marking: {e}");
            *lock_unpoisoned(&self.scan) = None;
            return 0;
        }
        id
    }

    /// Looks up the intro of the file at `path` from the folder's mark, answering from what the core kept when
    /// it can. Returns the run number, `0` when nothing started: no `ffmpeg`, or a marking run is going (it
    /// reports every file of the folder itself).
    pub fn lookup(self: Arc<Self>, path: String) -> u64 {
        let Some(ffmpeg) = self.ffmpeg.clone() else {
            return 0;
        };
        if lock_unpoisoned(&self.scan).is_some() {
            return 0;
        }
        self.stop_lookup();
        let run = self.new_run();
        *lock_unpoisoned(&self.lookup) = Some(run.clone());
        let observer = Arc::clone(&self.observer);
        let dir = self.dir.clone();
        let me = Arc::clone(&self);
        let job_run = run.clone();
        let spawned = std::thread::Builder::new()
            .name("lanterna-intro-lookup".into())
            .spawn(move || {
                let media = PathBuf::from(&path);
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let mark = media.parent().and_then(|f| intro::load_mark(&dir, f));
                    let Some(mark) = mark else {
                        return Some(None);
                    };
                    match intro::search_cached(&dir, &ffmpeg, &media, &mark, &job_run.stop) {
                        Ok((episode, found)) => Some(Some((format!("{episode:?}"), found))),
                        Err(IntroError::Cancelled) => None,
                        Err(e) => {
                            log::warn!("intro: search of {path} failed: {e}");
                            Some(None)
                        }
                    }
                }))
                .unwrap_or(Some(None));
                if !job_run.stop.load(Ordering::SeqCst) {
                    match outcome {
                        Some(Some((identity, found))) => {
                            me.observer
                                .searched(job_run.id, path, identity, found.map(Into::into));
                        }
                        Some(None) => observer.no_mark(job_run.id),
                        None => {}
                    }
                }
                me.release(&me.lookup, &job_run);
            });
        if let Err(e) = spawned {
            log::warn!("intro: cannot start the search: {e}");
            *lock_unpoisoned(&self.lookup) = None;
            return 0;
        }
        run.id
    }

    /// Forgets the mark of the series in `folder` and the answers kept for it, and stops every run. False when
    /// the mark could not be removed (the mark stays and nothing is stopped for good: look the file up again).
    pub fn forget(&self, folder: String) -> bool {
        self.cancel();
        let folder = PathBuf::from(folder);
        if let Err(e) = intro::clear_mark(&self.dir, &folder) {
            log::warn!("intro: cannot forget the mark of {}: {e}", folder.display());
            return false;
        }
        log::info!("intro: mark of {} cleared", folder.display());
        let dir = self.dir.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("lanterna-intro-prune".into())
            .spawn(move || intro::prune_cached_results(&dir, &folder))
        {
            log::warn!("intro: cannot start cache cleanup: {e}");
        }
        true
    }

    /// Stops every run (the file changes, a TV takes over, the window closes). Nothing more is reported for them.
    pub fn cancel(&self) {
        if let Some(run) = lock_unpoisoned(&self.scan).take() {
            run.stop.store(true, Ordering::SeqCst);
        }
        self.stop_lookup();
    }

    /// Stops the lookup for the open file, not the marking run (a new file of the same folder opened).
    pub fn cancel_lookup(&self) {
        self.stop_lookup();
    }

    /// A marking run (which then searches the folder) is going.
    pub fn is_scanning(&self) -> bool {
        lock_unpoisoned(&self.scan).is_some()
    }
}

impl SeriesIntro {
    fn new_run(&self) -> Run {
        Run {
            id: self.next_run.fetch_add(1, Ordering::SeqCst),
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    fn stop_lookup(&self) {
        if let Some(run) = lock_unpoisoned(&self.lookup).take() {
            run.stop.store(true, Ordering::SeqCst);
        }
    }

    /// Frees the slot of `run`, telling nobody.
    fn release(&self, slot: &Mutex<Option<Run>>, run: &Run) {
        let mut slot = lock_unpoisoned(slot);
        if slot
            .as_ref()
            .is_some_and(|s| Arc::ptr_eq(&s.stop, &run.stop))
        {
            *slot = None;
        }
    }
}

struct Scan {
    observer: Arc<dyn IntroObserver>,
    dir: PathBuf,
    ffmpeg: PathBuf,
    path: PathBuf,
    range: (f64, f64),
    info: MarkInfo,
    run: Run,
    owner: Arc<SeriesIntro>,
}

impl Scan {
    /// Frees the run's slot before the observer hears the end: it may ask for a lookup at once, and a lookup
    /// is refused while a marking run still holds the slot.
    fn release_slot(&self) {
        self.owner.release(&self.owner.scan, &self.run);
    }

    fn live(&self) -> bool {
        !self.run.stop.load(Ordering::SeqCst)
    }

    /// Marks the stretch, then searches the other files of the folder.
    fn run(&self) {
        let (start, end) = self.range;
        let stop = &self.run.stop;
        let make = || {
            let episode = EpisodeIdentity::read(&self.path)?;
            let mark = intro::mark_file(&self.ffmpeg, &self.path, start, end, &self.info, stop)?;
            let found = Found {
                start,
                end,
                votes: 0,
                partial: false,
            };
            intro::save_mark(&self.dir, &self.path, &episode, &mark, found, stop)?;
            Ok::<_, IntroError>((mark, found))
        };
        let (mark, found) = match make() {
            Ok(made) => made,
            Err(IntroError::Cancelled) => return,
            Err(e) => {
                log::warn!("intro: marking failed: {e}");
                if self.live() {
                    let failure = match e {
                        IntroError::BadRange => IntroFailure::BadRange,
                        IntroError::TooQuiet => IntroFailure::TooQuiet,
                        _ => IntroFailure::Unreadable,
                    };
                    self.release_slot();
                    self.observer.mark_failed(self.run.id, failure);
                }
                return;
            }
        };
        if !self.live() {
            return;
        }
        log::info!(
            "intro: marked {start:.1}-{end:.1} s of {}, {} hashes; searching the other episodes",
            self.path.display(),
            mark.hash_count()
        );
        self.observer.marked(self.run.id, found.into());
        let items = FolderPlaylist::for_file(&self.path);
        let others = intro::search_order(items.items(), &self.path);
        let (mut found_count, total) = (0u32, others.len() as u32);
        for other in others {
            if !self.live() {
                return;
            }
            match intro::search_cached(&self.dir, &self.ffmpeg, &other, &mark, stop) {
                Ok((episode, found)) => {
                    found_count += u32::from(found.is_some());
                    log::info!("intro: {} -> {found:?}", other.display());
                    if self.live() {
                        self.observer.searched(
                            self.run.id,
                            other.to_string_lossy().into_owned(),
                            format!("{episode:?}"),
                            found.map(Into::into),
                        );
                    }
                }
                Err(IntroError::Cancelled) => return,
                Err(e) => log::warn!("intro: search of {} failed: {e}", other.display()),
            }
        }
        if self.live() {
            self.release_slot();
            self.observer.scan_done(self.run.id, found_count, total);
        }
    }
}
