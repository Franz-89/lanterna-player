//! "Mark the intro": the user marks where the opening starts and ends in one episode, the core
//! fingerprints that stretch, and the same sound is looked for in the other episodes of the folder.
//! A found intro joins the skip button of the chapters (chapters win when a file has both).

use crate::app::App;
use crate::menus::menu::IntroMenu;
use crate::strings::{self, Key};
use crate::video::engine::CoreEvent;
use lanterna_core::MediaProfile;
use lanterna_core::library::playlist::FolderPlaylist;
use lanterna_core::media::chapters::{ChapterKind, SkipSegment};
use lanterna_core::media::intro::{
    self, EpisodeIdentity, Found, IntroError, IntroMark, MAX_MARK_SECONDS, MIN_MARK_SECONDS,
    MarkInfo,
};
use lanterna_core::media::tracks::Track;
use lanterna_core::speech::source::{has_audio, selected_audio_stream};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// What the intro worker threads tell the window.
#[derive(Debug, Clone)]
pub(crate) enum Event {
    /// The mark is made and kept; the other episodes are searched next.
    Marked {
        stop: Arc<AtomicBool>,
        path: PathBuf,
        episode: EpisodeIdentity,
        mark: Arc<IntroMark>,
        found: Found,
    },
    /// The mark could not be made.
    MarkFailed(Arc<AtomicBool>, IntroError),
    /// One episode was searched for a mark made in the folder.
    Searched {
        stop: Arc<AtomicBool>,
        path: PathBuf,
        episode: EpisodeIdentity,
        mark: Arc<IntroMark>,
        found: Option<Found>,
    },
    /// All the other episodes were searched.
    ScanDone {
        stop: Arc<AtomicBool>,
        found: usize,
        total: usize,
    },
    /// The folder of the opened file has no mark, or the search of that file failed.
    NoMark(Arc<AtomicBool>),
}

/// What the window knows about the intro of the series in the open folder.
#[derive(Default)]
pub(crate) struct IntroState {
    /// The start the user marked and the file it is in, waiting for the end.
    pending: Option<(PathBuf, f64)>,
    /// The folder `mark` and `results` belong to.
    folder: Option<PathBuf>,
    mark: Option<Arc<IntroMark>>,
    /// What searches found so far, by episode identity and mark id.
    results: HashMap<(EpisodeIdentity, String), Option<Found>>,
    /// The identity (path, size, change time) a worker read for each file it searched. Reading it
    /// takes a disk access, so the window thread only looks it up here and never reads it.
    identities: HashMap<PathBuf, EpisodeIdentity>,
    /// Marking and then searching the folder: stopped when the folder changes or the mark is cleared.
    scan: Option<Arc<AtomicBool>>,
    /// Looking for the intro in the open file.
    lookup: Option<Arc<AtomicBool>>,
    /// The intro joined to the skip button of the open file.
    applied: Option<Found>,
    /// The file `intro_loaded` last found fingerprintable and looked the intro up for.
    looked_up: Option<PathBuf>,
}

/// Whether the intro of `file` still has to be looked up: it can be fingerprinted now and no
/// lookup was made for it yet (the audio track of a new file is known only after it loaded).
pub(super) fn lookup_due(file: Option<&Path>, looked_up: Option<&Path>) -> bool {
    file.is_some() && file != looked_up
}

impl IntroState {
    fn stop_lookup(&mut self) {
        if let Some(stop) = self.lookup.take() {
            stop.store(true, Ordering::SeqCst);
        }
    }

    fn stop_all(&mut self) {
        self.stop_lookup();
        if let Some(stop) = self.scan.take() {
            stop.store(true, Ordering::SeqCst);
        }
    }

    pub(super) fn set_folder(&mut self, folder: Option<PathBuf>) {
        if self.folder != folder {
            self.stop_all();
            *self = Self {
                folder,
                ..Self::default()
            };
        }
    }

    pub(super) fn defer_lookup(&self) -> bool {
        self.scan.is_some()
    }

    pub(super) fn accepts_scan(&self, stop: &Arc<AtomicBool>) -> bool {
        self.scan
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, stop))
    }

    pub(super) fn start_scan(&mut self) -> Arc<AtomicBool> {
        self.stop_all();
        let stop = Arc::new(AtomicBool::new(false));
        self.scan = Some(Arc::clone(&stop));
        stop
    }

    pub(super) fn start_lookup(&mut self) -> Arc<AtomicBool> {
        self.stop_lookup();
        let stop = Arc::new(AtomicBool::new(false));
        self.lookup = Some(Arc::clone(&stop));
        stop
    }

    /// Restores the persisted mark after a failed Forget and reports whether skip ranges need rebuilding.
    pub(super) fn restore_saved_mark(&mut self, saved: Option<IntroMark>) -> bool {
        self.looked_up = None;
        let Some(saved) = saved else {
            return false;
        };
        if self.mark.as_ref().is_some_and(|mark| mark.id == saved.id) {
            return false;
        }
        self.mark = Some(Arc::new(saved));
        self.results.clear();
        true
    }

    fn known_result(&self, path: &Path) -> Option<Option<Found>> {
        let mark = self.mark.as_ref()?;
        self.result_for(self.identities.get(path)?.clone(), &mark.id)
    }

    pub(super) fn result_for(
        &self,
        episode: EpisodeIdentity,
        mark_id: &str,
    ) -> Option<Option<Found>> {
        self.results.get(&(episode, mark_id.to_owned())).copied()
    }

    /// Remembers the identity a worker read for `path`.
    pub(super) fn record_identity(&mut self, path: &Path, episode: &EpisodeIdentity) {
        self.identities.insert(path.to_path_buf(), episode.clone());
    }

    pub(super) fn record_result(
        &mut self,
        episode: EpisodeIdentity,
        mark_id: &str,
        found: Option<Found>,
    ) {
        self.results.insert((episode, mark_id.to_owned()), found);
    }
}

fn notify(events: &crate::video::engine::Events, event: Event) {
    events.push(CoreEvent::Intro(event));
}

impl App {
    fn intro_dir(&self) -> PathBuf {
        self.speech.dirs.data.join("intro")
    }

    /// The source can establish the scan's folder before the selected audio track is known.
    fn intro_source(&self) -> Option<&Path> {
        let info = self.info.as_ref()?;
        let path = Path::new(&info.path);
        (self.has_media
            && path.is_absolute()
            && MediaProfile::for_info(info).series
            && !info.insta360_preview
            && has_audio(&info.tracks))
        .then_some(path)
    }

    fn intro_audio(&self) -> Option<(&Path, u32, &Track)> {
        let path = self.intro_source()?;
        if self.loading
            || self.cast_active()
            || self.st.path.as_deref().map(Path::new) != Some(path)
        {
            return None;
        }
        let (index, track) =
            selected_audio_stream(&self.info.as_ref()?.tracks, self.st.audio_track)?;
        Some((path, index, track))
    }

    /// The open file when its sound can be fingerprinted: a local video with a selected audio track.
    fn intro_file(&self) -> Option<&Path> {
        self.intro_audio().map(|(path, _, _)| path)
    }

    pub(crate) fn intro_menu_state(&self) -> IntroMenu {
        let file = self.intro_file();
        let intro = &self.series.intro;
        let pending = intro
            .pending
            .as_ref()
            .filter(|(path, _)| Some(path.as_path()) == file);
        IntroMenu {
            can_mark: file.is_some(),
            start_at: pending.map(|(_, start)| *start),
            has_mark: intro.mark.is_some() || intro.scan.is_some() || pending.is_some(),
        }
    }

    /// A new file opened: its intro comes from the series' mark, unless its chapters have one.
    pub(crate) fn intro_loaded(&mut self) {
        let folder = self
            .intro_source()
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        let intro = &mut self.series.intro;
        intro.set_folder(folder);
        intro.stop_lookup();
        intro.applied = None;
        intro.looked_up = None;
        // A file opened again may have been replaced: a worker reads its identity anew.
        if let Some(path) = self.intro_source().map(Path::to_path_buf) {
            self.series.intro.identities.remove(&path);
        }
        self.intro_lookup();
    }

    pub(crate) fn intro_closed(&mut self) {
        self.series.intro.stop_all();
        self.series.intro = IntroState::default();
    }

    fn intro_lookup(&mut self) {
        let Some(path) = self.intro_file().map(Path::to_path_buf) else {
            return;
        };
        self.series
            .intro
            .set_folder(path.parent().map(Path::to_path_buf));
        self.series.intro.looked_up = Some(path.clone());
        if self
            .series
            .skip
            .segments()
            .iter()
            .any(|s| s.kind == ChapterKind::Intro)
        {
            return;
        }
        if let Some(found) = self.series.intro.known_result(&path) {
            if let Some(found) = found {
                self.intro_apply(found);
            }
            return;
        }
        // The folder scan owns searches until it finishes. Its events can supply this file's answer.
        if self.series.intro.defer_lookup() {
            return;
        }
        let Some(ffmpeg) = crate::speech::procs::bundled_ffmpeg().filter(|p| p.is_file()) else {
            return;
        };
        let stop = self.series.intro.start_lookup();
        let (events, dir) = (Arc::clone(&self.events), self.intro_dir());
        let known = self.series.intro.mark.clone();
        let spawned = std::thread::Builder::new()
            .name("lanterna-intro-lookup".into())
            .spawn(move || {
                let Some(mark) =
                    known.or_else(|| intro::load_mark(&dir, path.parent()?).map(Arc::new))
                else {
                    notify(&events, Event::NoMark(stop));
                    return;
                };
                match intro::search_cached(&dir, &ffmpeg, &path, &mark, &stop) {
                    Ok((episode, found)) => notify(
                        &events,
                        Event::Searched {
                            stop,
                            path,
                            episode,
                            mark,
                            found,
                        },
                    ),
                    Err(IntroError::Cancelled) => {}
                    Err(e) => {
                        log::warn!("intro: search of {} failed: {e}", path.display());
                        notify(&events, Event::NoMark(stop));
                    }
                }
            });
        if let Err(e) = spawned {
            self.series.intro.lookup = None;
            log::warn!("intro: cannot start the search: {e}");
        }
    }

    /// Playback state changed: a file that could not be fingerprinted when it opened (its audio
    /// track was not selected yet) gets its intro looked up now.
    pub(crate) fn intro_state_changed(&mut self) {
        if lookup_due(self.intro_file(), self.series.intro.looked_up.as_deref()) {
            self.intro_lookup();
        }
    }

    /// The skip ranges were rebuilt: joins the intro known for `path` again.
    pub(super) fn intro_reapply(&mut self, path: &Path) {
        self.series.intro.applied = None;
        if let Some(found) = self.series.intro.known_result(path).flatten() {
            self.intro_apply(found);
        }
    }

    /// Joins an intro to the skip button of the open file.
    fn intro_apply(&mut self, found: Found) {
        let Some(info) = self.info.as_ref() else {
            return;
        };
        if self
            .series
            .skip
            .segments()
            .iter()
            .any(|s| s.kind == ChapterKind::Intro)
        {
            return;
        }
        let end = if info.duration > 0.0 {
            found.end.min(info.duration)
        } else {
            found.end
        };
        let segment = SkipSegment {
            kind: ChapterKind::Intro,
            start: found.start,
            end,
        };
        if end > found.start && self.series.skip.add_segment(segment) {
            log::info!(
                "intro: offering {:.1}-{:.1} s (votes {}, partial {})",
                found.start,
                end,
                found.votes,
                found.partial
            );
            self.series.intro.applied = Some(found);
            self.series_ensure_timer();
        }
    }

    /// Shift+X: the first press marks where the intro starts, the second where it ends.
    pub(crate) fn mark_intro(&mut self) {
        let waiting = self
            .series
            .intro
            .pending
            .as_ref()
            .is_some_and(|(path, start)| {
                Some(path.as_path()) == self.intro_file() && self.st.position > *start
            });
        if waiting {
            self.mark_intro_end();
        } else {
            self.mark_intro_start();
        }
    }

    pub(crate) fn mark_intro_start(&mut self) {
        let Some(path) = self.intro_file() else {
            self.osd(crate::controls::osd::Osd::warning(Key::IntroUnavailable));
            return;
        };
        let start = self.st.position.max(0.0);
        log::info!("intro: start marked at {start:.1} s");
        self.series.intro.pending = Some((path.to_path_buf(), start));
        let text = strings::text_with(
            Key::IntroStartSet,
            &[(
                "time",
                &lanterna_core::common::time_format::format_clock(start),
            )],
        );
        self.osd(crate::controls::osd::Osd::Message(text));
    }

    pub(crate) fn mark_intro_end(&mut self) {
        let Some((path, audio_index, track)) = self.intro_audio() else {
            self.osd(crate::controls::osd::Osd::warning(Key::IntroUnavailable));
            return;
        };
        let Some((marked, start)) = self.series.intro.pending.clone() else {
            self.osd(Key::IntroNoStart);
            return;
        };
        if marked != path {
            self.osd(Key::IntroNoStart);
            return;
        }
        let end = self.st.position;
        let seconds = end - start;
        if !(MIN_MARK_SECONDS..=MAX_MARK_SECONDS).contains(&seconds) {
            self.osd(crate::controls::osd::Osd::warning(Key::IntroBadRange));
            return;
        }
        let Some(ffmpeg) = crate::speech::procs::bundled_ffmpeg().filter(|p| p.is_file()) else {
            self.osd(crate::controls::osd::Osd::error(Key::SpeechErrorFfmpeg));
            return;
        };
        let Some(info) = self.info.as_ref() else {
            return;
        };
        let mark_info = MarkInfo {
            audio_index,
            language: track.lang.clone(),
            episode_seconds: info.duration,
        };
        let path = path.to_path_buf();
        let stop = self.series.intro.start_scan();
        self.series.intro.pending = None;
        self.series.intro.mark = None;
        self.series.intro.results.clear();
        log::info!("intro: marking {start:.1}-{end:.1} s of {}", path.display());
        self.osd(Key::IntroLearning);
        let (events, dir) = (Arc::clone(&self.events), self.intro_dir());
        let spawned = std::thread::Builder::new()
            .name("lanterna-intro-scan".into())
            .spawn(move || {
                scan(
                    &events,
                    &dir,
                    &ffmpeg,
                    &path,
                    (start, end),
                    &mark_info,
                    &stop,
                )
            });
        if let Err(e) = spawned {
            log::warn!("intro: cannot start marking: {e}");
            self.series.intro.scan = None;
            self.osd(crate::controls::osd::Osd::error(Key::IntroFailed));
        }
    }

    /// Forgets the mark of the series, the answers kept for it and the intro offered now.
    pub(crate) fn clear_intro(&mut self) {
        let Some(path) = self.info.as_ref().map(|i| PathBuf::from(&i.path)) else {
            return;
        };
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let dir = self.intro_dir();
        self.series.intro.stop_all();
        if let Err(e) = intro::clear_mark(&dir, &folder) {
            log::warn!("intro: cannot forget the mark of {}: {e}", folder.display());
            if self
                .series
                .intro
                .restore_saved_mark(intro::load_mark(&dir, &folder))
            {
                self.series_rebuild_skip();
            }
            self.intro_lookup();
            return;
        }
        self.series.intro = IntroState {
            folder: Some(folder.clone()),
            looked_up: Some(path),
            ..IntroState::default()
        };
        log::info!("intro: mark of {} cleared", folder.display());
        // The segment came from the mark: rebuild the skip ranges from the chapters alone.
        self.series_rebuild_skip();
        self.osd(Key::IntroCleared);
        if let Err(e) = std::thread::Builder::new()
            .name("lanterna-intro-prune".into())
            .spawn(move || intro::prune_cached_results(&dir, &folder))
        {
            log::warn!("intro: cannot start cache cleanup: {e}");
        }
    }

    pub(crate) fn on_intro_event(&mut self, event: Event) {
        match event {
            Event::Marked {
                stop,
                path,
                episode,
                mark,
                found,
            } if self.series.intro.accepts_scan(&stop) => {
                log::info!(
                    "intro: marked {:.1}-{:.1} s of {}, {} hashes; searching the other episodes",
                    found.start,
                    found.end,
                    path.display(),
                    mark.hash_count()
                );
                self.series.intro.results.clear();
                self.series.intro.record_identity(&path, &episode);
                self.series
                    .intro
                    .record_result(episode, &mark.id, Some(found));
                self.series.intro.mark = Some(mark);
                self.series_rebuild_skip();
                self.osd(Key::IntroSearching);
            }
            Event::MarkFailed(stop, error) if self.series.intro.accepts_scan(&stop) => {
                self.series.intro.scan = None;
                self.intro_lookup();
                log::warn!("intro: marking failed: {error}");
                let key = match error {
                    IntroError::BadRange => Key::IntroBadRange,
                    IntroError::TooQuiet => Key::IntroTooQuiet,
                    _ => Key::IntroFailed,
                };
                self.osd(crate::controls::osd::Osd::warning(key));
            }
            Event::Searched {
                stop,
                path,
                episode,
                mark,
                found,
            } => {
                let scanning = self.series.intro.accepts_scan(&stop);
                let looking = self
                    .series
                    .intro
                    .lookup
                    .as_ref()
                    .is_some_and(|c| Arc::ptr_eq(c, &stop));
                if !scanning && !looking {
                    return;
                }
                if looking {
                    self.series.intro.lookup = None;
                    self.series.intro.mark = Some(Arc::clone(&mark));
                }
                if self.series.intro.mark.as_ref().map(|m| &m.id) != Some(&mark.id) {
                    return;
                }
                log::info!("intro: {} -> {found:?}", path.display());
                // The worker checked that the file still had this identity when it finished.
                let apply = found.is_some()
                    && self.intro_file() == Some(path.as_path())
                    && self.series.intro.applied.is_none();
                self.series.intro.record_identity(&path, &episode);
                self.series.intro.record_result(episode, &mark.id, found);
                if apply && let Some(found) = found {
                    self.intro_apply(found);
                }
            }
            Event::ScanDone { stop, found, total } if self.series.intro.accepts_scan(&stop) => {
                self.series.intro.scan = None;
                // A new or unreadable file may have been outside the scan's results.
                self.intro_lookup();
                log::info!("intro: found in {found} of {total} other episodes");
                if total > 0 {
                    self.osd(crate::controls::osd::Osd::Message(strings::text_with(
                        Key::IntroFoundIn,
                        &[("found", &found.to_string()), ("total", &total.to_string())],
                    )));
                } else {
                    self.osd(Key::IntroMarked);
                }
            }
            Event::NoMark(stop)
                if self
                    .series
                    .intro
                    .lookup
                    .as_ref()
                    .is_some_and(|c| Arc::ptr_eq(c, &stop)) =>
            {
                self.series.intro.lookup = None;
            }
            _ => {}
        }
    }
}

/// The scan thread: marks the stretch, then searches the other files of the folder.
fn scan(
    events: &crate::video::engine::Events,
    dir: &Path,
    ffmpeg: &Path,
    path: &Path,
    (start, end): (f64, f64),
    info: &MarkInfo,
    stop: &Arc<AtomicBool>,
) {
    let make_mark = || {
        let episode = EpisodeIdentity::read(path)?;
        let mark = intro::mark_file(ffmpeg, path, start, end, info, stop)?;
        let found = Found {
            start,
            end,
            votes: 0,
            partial: false,
        };
        intro::save_mark(dir, path, &episode, &mark, found, stop)?;
        Ok((Arc::new(mark), episode, found))
    };
    let (mark, episode, found) = match make_mark() {
        Ok(marked) => marked,
        Err(IntroError::Cancelled) => return,
        Err(e) => {
            notify(events, Event::MarkFailed(Arc::clone(stop), e));
            return;
        }
    };
    notify(
        events,
        Event::Marked {
            stop: Arc::clone(stop),
            path: path.to_path_buf(),
            episode,
            mark: Arc::clone(&mark),
            found,
        },
    );
    let items = FolderPlaylist::for_file(path);
    let others = intro::search_order(items.items(), path);
    let (mut found_count, total) = (0, others.len());
    for other in others {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        match intro::search_cached(dir, ffmpeg, &other, &mark, stop) {
            Ok((episode, found)) => {
                found_count += usize::from(found.is_some());
                notify(
                    events,
                    Event::Searched {
                        stop: Arc::clone(stop),
                        path: other,
                        episode,
                        mark: Arc::clone(&mark),
                        found,
                    },
                );
            }
            Err(IntroError::Cancelled) => return,
            Err(e) => log::warn!("intro: search of {} failed: {e}", other.display()),
        }
    }
    notify(
        events,
        Event::ScanDone {
            stop: Arc::clone(stop),
            found: found_count,
            total,
        },
    );
}
