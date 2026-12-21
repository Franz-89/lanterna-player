//! "Mark the intro": the user marks where the opening starts and ends in one episode, the core
//! fingerprints that stretch, and the same sound is looked for in the other episodes of the folder.
//! A found intro joins the skip button of the chapters (chapters win when a file has both).
//! Same behaviour as `windows/src/series/intro.rs`. The work runs on worker threads at a low
//! priority and reports through the controller's bridge.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use lanterna_core::MediaProfile;
use lanterna_core::library::playlist::FolderPlaylist;
use lanterna_core::media::chapters::{ChapterKind, SkipSegment};
use lanterna_core::media::intro::{
    self, EpisodeIdentity, Found, IntroError, IntroMark, MAX_MARK_SECONDS, MIN_MARK_SECONDS,
    MarkInfo,
};
use lanterna_core::speech::source::{has_audio, selected_audio_stream};

use crate::app::controller::Raw;
use crate::app::state::Inner;
use crate::i18n::{self, Key};
use crate::menus::IntroMenu;
use crate::theme;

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

    fn accepts_lookup(&self, stop: &Arc<AtomicBool>) -> bool {
        self.lookup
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
        self.result_for(EpisodeIdentity::read(path).ok()?, &mark.id)
    }

    pub(super) fn result_for(
        &self,
        episode: EpisodeIdentity,
        mark_id: &str,
    ) -> Option<Option<Found>> {
        self.results.get(&(episode, mark_id.to_owned())).copied()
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

/// The open file when it can be fingerprinted, with what the marking needs to know about it.
struct Source {
    path: PathBuf,
    audio_index: u32,
    language: Option<String>,
    duration: f64,
}

/// Lowers the priority of the calling worker thread; the ffmpeg it starts inherits it, so a
/// search never competes with playback.
fn lower_priority() {
    // SAFETY: setpriority only reads its integer arguments; `who` 0 is the calling thread.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 15);
    }
}

fn notify(bridge: &Arc<crate::app::controller::Bridge>, event: Event) {
    bridge.push(Raw::Intro(event));
}

impl Inner {
    fn intro_dir(&self) -> PathBuf {
        self.speech.borrow().dirs.data.join("intro")
    }

    /// The open file when its sound can be fingerprinted: a local video with a selected internal
    /// audio track, loaded, not cast.
    fn intro_audio(&self) -> Option<Source> {
        if self.s.borrow().loading > 0 || self.cast_active() {
            return None;
        }
        let info = self.controller.media()?;
        let path = PathBuf::from(&info.path);
        if !(path.is_absolute()
            && MediaProfile::for_info(&info).series
            && !info.insta360_preview
            && has_audio(&info.tracks))
        {
            return None;
        }
        let (audio_index, track) =
            selected_audio_stream(&info.tracks, self.controller.state().audio_track)?;
        Some(Source {
            path,
            audio_index,
            language: track.lang.clone(),
            duration: info.duration,
        })
    }

    /// The source can establish the scan's folder before the selected audio track is known.
    fn intro_folder_of_open_file(&self) -> Option<PathBuf> {
        let info = self.controller.media()?;
        let path = Path::new(&info.path);
        (path.is_absolute()
            && MediaProfile::for_info(&info).series
            && !info.insta360_preview
            && has_audio(&info.tracks))
        .then(|| path.parent().map(Path::to_path_buf))
        .flatten()
    }

    pub(crate) fn intro_menu_state(&self) -> IntroMenu {
        let file = self.intro_audio().map(|s| s.path);
        let sr = self.series.borrow();
        let intro = &sr.intro;
        let pending = intro
            .pending
            .as_ref()
            .filter(|(path, _)| Some(path) == file.as_ref());
        IntroMenu {
            can_mark: file.is_some(),
            start_at: pending.map(|(_, start)| *start),
            has_mark: intro.mark.is_some() || intro.scan.is_some() || pending.is_some(),
        }
    }

    /// A new file opened: its intro comes from the series' mark, unless its chapters have one.
    pub(crate) fn intro_loaded(self: &Rc<Self>) {
        let folder = self.intro_folder_of_open_file();
        {
            let mut sr = self.series.borrow_mut();
            let intro = &mut sr.intro;
            intro.set_folder(folder);
            intro.stop_lookup();
            intro.applied = None;
            intro.looked_up = None;
        }
        self.intro_lookup();
    }

    /// Nothing is open any more, the window closes or a cast starts: every worker stops (its
    /// ffmpeg is killed by the core) and what was learnt for the folder is dropped.
    pub(crate) fn intro_closed(&self) {
        let mut sr = self.series.borrow_mut();
        sr.intro.stop_all();
        sr.intro = IntroState::default();
    }

    fn intro_lookup(self: &Rc<Self>) {
        let Some(path) = self.intro_audio().map(|s| s.path) else {
            return;
        };
        let (events, dir) = (self.controller.bridge(), self.intro_dir());
        let (stop, known, ffmpeg) = {
            let mut sr = self.series.borrow_mut();
            sr.intro.set_folder(path.parent().map(Path::to_path_buf));
            sr.intro.looked_up = Some(path.clone());
            if sr
                .skip
                .segments()
                .iter()
                .any(|s| s.kind == ChapterKind::Intro)
            {
                return;
            }
            if let Some(found) = sr.intro.known_result(&path) {
                drop(sr);
                if let Some(found) = found {
                    self.intro_apply(found);
                }
                return;
            }
            // The folder scan owns searches until it finishes. Its events can supply this file's answer.
            if sr.intro.defer_lookup() {
                return;
            }
            let Some(ffmpeg) = crate::cast::find_ffmpeg() else {
                return;
            };
            (sr.intro.start_lookup(), sr.intro.mark.clone(), ffmpeg)
        };
        let spawned = std::thread::Builder::new()
            .name("lanterna-intro-lookup".into())
            .spawn(move || {
                lower_priority();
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
            self.series.borrow_mut().intro.lookup = None;
            log::warn!("intro: cannot start the search: {e}");
        }
    }

    /// Playback state changed: a file that could not be fingerprinted when it opened (its audio
    /// track was not selected yet) gets its intro looked up now.
    pub(crate) fn intro_state_changed(self: &Rc<Self>) {
        // The state ticks often: a file already looked up (or reset) costs nothing here, and
        // neither do audio files and images, which have no intro to look for.
        if self.series.borrow().intro.looked_up.is_some() || !self.s.borrow().has_video {
            return;
        }
        let file = self.intro_audio().map(|s| s.path);
        let due = lookup_due(
            file.as_deref(),
            self.series.borrow().intro.looked_up.as_deref(),
        );
        if due {
            self.intro_lookup();
        }
    }

    /// The skip ranges were rebuilt: joins the intro known for `path` again.
    fn intro_reapply(self: &Rc<Self>, path: &Path) {
        let found = {
            let mut sr = self.series.borrow_mut();
            sr.intro.applied = None;
            sr.intro.known_result(path).flatten()
        };
        if let Some(found) = found {
            self.intro_apply(found);
        }
    }

    /// Builds the skip ranges again from the chapters and, when the file has no intro chapter, the
    /// intro found by sound.
    pub(crate) fn series_rebuild_skip(self: &Rc<Self>) {
        let Some(info) = self.controller.media() else {
            return;
        };
        let segments = if MediaProfile::for_info(&info).series {
            lanterna_core::media::chapters::skip_segments(&info.chapters, info.duration)
        } else {
            Vec::new()
        };
        let mode = self.controller.settings().skip_intro;
        self.series.borrow_mut().skip =
            lanterna_core::media::skip::SkipTracker::new(segments, mode);
        self.intro_reapply(Path::new(&info.path));
        self.series_hide_prompts();
        self.series_ensure_timer();
    }

    /// Joins an intro to the skip button of the open file. A result for another file, or for an
    /// earlier load of this one, is dropped.
    fn intro_apply(self: &Rc<Self>, found: Found) {
        let Some(info) = self.controller.media() else {
            return;
        };
        let applied = {
            let mut sr = self.series.borrow_mut();
            if sr.loaded_at != Some(info.loaded_at)
                || sr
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
            let added = end > found.start && sr.skip.add_segment(segment);
            if added {
                sr.intro.applied = Some(found);
            }
            added.then_some(end)
        };
        if let Some(end) = applied {
            log::info!(
                "intro: offering {:.1}-{:.1} s (votes {}, partial {})",
                found.start,
                end,
                found.votes,
                found.partial
            );
            self.series_ensure_timer();
        }
    }

    /// Shift+X: the first press marks where the intro starts, the second where it ends.
    pub(crate) fn mark_intro(self: &Rc<Self>) {
        let file = self.intro_audio().map(|s| s.path);
        let position = self.controller.state().position;
        let waiting = self
            .series
            .borrow()
            .intro
            .pending
            .as_ref()
            .is_some_and(|(path, start)| Some(path) == file.as_ref() && position > *start);
        if waiting {
            self.mark_intro_end();
        } else {
            self.mark_intro_start();
        }
    }

    pub(crate) fn mark_intro_start(self: &Rc<Self>) {
        let Some(source) = self.intro_audio() else {
            self.osd_warning(|| i18n::text(Key::IntroUnavailable).to_owned());
            return;
        };
        let start = self.controller.state().position.max(0.0);
        log::info!("intro: start marked at {start:.1} s");
        self.series.borrow_mut().intro.pending = Some((source.path, start));
        self.osd(
            move || {
                i18n::text_with(
                    Key::IntroStartSet,
                    &[(
                        "time",
                        &lanterna_core::common::time_format::format_clock(start),
                    )],
                )
            },
            theme::OSD_HOLD,
        );
    }

    pub(crate) fn mark_intro_end(self: &Rc<Self>) {
        let Some(source) = self.intro_audio() else {
            self.osd_warning(|| i18n::text(Key::IntroUnavailable).to_owned());
            return;
        };
        let pending = self.series.borrow().intro.pending.clone();
        let Some((marked, start)) = pending.filter(|(marked, _)| *marked == source.path) else {
            self.osd(|| i18n::text(Key::IntroNoStart).to_owned(), theme::OSD_HOLD);
            return;
        };
        let end = self.controller.state().position;
        let seconds = end - start;
        if !(MIN_MARK_SECONDS..=MAX_MARK_SECONDS).contains(&seconds) {
            self.osd_warning(|| i18n::text(Key::IntroBadRange).to_owned());
            return;
        }
        let Some(ffmpeg) = crate::cast::find_ffmpeg() else {
            self.osd_error(|| i18n::text(Key::SpeechErrorFfmpeg).to_owned());
            return;
        };
        let mark_info = MarkInfo {
            audio_index: source.audio_index,
            language: source.language,
            episode_seconds: source.duration,
        };
        let stop = {
            let mut sr = self.series.borrow_mut();
            let stop = sr.intro.start_scan();
            sr.intro.pending = None;
            sr.intro.mark = None;
            sr.intro.results.clear();
            stop
        };
        log::info!(
            "intro: marking {start:.1}-{end:.1} s of {}",
            marked.display()
        );
        self.osd(
            || i18n::text(Key::IntroLearning).to_owned(),
            theme::OSD_HOLD,
        );
        let (events, dir) = (self.controller.bridge(), self.intro_dir());
        let spawned = std::thread::Builder::new()
            .name("lanterna-intro-scan".into())
            .spawn(move || {
                lower_priority();
                scan(
                    &events,
                    &dir,
                    &ffmpeg,
                    &marked,
                    (start, end),
                    &mark_info,
                    &stop,
                )
            });
        if let Err(e) = spawned {
            log::warn!("intro: cannot start marking: {e}");
            self.series.borrow_mut().intro.scan = None;
            self.osd_error(|| i18n::text(Key::IntroFailed).to_owned());
        }
    }

    /// Forgets the mark of the series, the answers kept for it and the intro offered now.
    pub(crate) fn clear_intro(self: &Rc<Self>) {
        let Some(path) = self.controller.media().map(|i| PathBuf::from(i.path)) else {
            return;
        };
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let dir = self.intro_dir();
        self.series.borrow_mut().intro.stop_all();
        if let Err(e) = intro::clear_mark(&dir, &folder) {
            log::warn!("intro: cannot forget the mark of {}: {e}", folder.display());
            let restored = self
                .series
                .borrow_mut()
                .intro
                .restore_saved_mark(intro::load_mark(&dir, &folder));
            if restored {
                self.series_rebuild_skip();
            }
            self.intro_lookup();
            return;
        }
        self.series.borrow_mut().intro = IntroState {
            folder: Some(folder.clone()),
            looked_up: Some(path),
            ..IntroState::default()
        };
        log::info!("intro: mark of {} cleared", folder.display());
        // The segment came from the mark: rebuild the skip ranges from the chapters alone.
        self.series_rebuild_skip();
        self.osd(|| i18n::text(Key::IntroCleared).to_owned(), theme::OSD_HOLD);
        if let Err(e) = std::thread::Builder::new()
            .name("lanterna-intro-prune".into())
            .spawn(move || {
                lower_priority();
                intro::prune_cached_results(&dir, &folder)
            })
        {
            log::warn!("intro: cannot start cache cleanup: {e}");
        }
    }

    pub(crate) fn on_intro_event(self: &Rc<Self>, event: Event) {
        match event {
            Event::Marked {
                stop,
                path,
                episode,
                mark,
                found,
            } if self.series.borrow().intro.accepts_scan(&stop) => {
                log::info!(
                    "intro: marked {:.1}-{:.1} s of {}, {} hashes; searching the other episodes",
                    found.start,
                    found.end,
                    path.display(),
                    mark.hash_count()
                );
                {
                    let mut sr = self.series.borrow_mut();
                    sr.intro.results.clear();
                    sr.intro.record_result(episode, &mark.id, Some(found));
                    sr.intro.mark = Some(mark);
                }
                self.series_rebuild_skip();
                self.osd(
                    || i18n::text(Key::IntroSearching).to_owned(),
                    theme::OSD_HOLD,
                );
            }
            Event::MarkFailed(stop, error) if self.series.borrow().intro.accepts_scan(&stop) => {
                self.series.borrow_mut().intro.scan = None;
                self.intro_lookup();
                log::warn!("intro: marking failed: {error}");
                let key = match error {
                    IntroError::BadRange => Key::IntroBadRange,
                    IntroError::TooQuiet => Key::IntroTooQuiet,
                    _ => Key::IntroFailed,
                };
                self.osd_warning(move || i18n::text(key).to_owned());
            }
            Event::Searched {
                stop,
                path,
                episode,
                mark,
                found,
            } => {
                let open = self.intro_audio().map(|s| s.path);
                let apply = {
                    let mut sr = self.series.borrow_mut();
                    let scanning = sr.intro.accepts_scan(&stop);
                    let looking = sr.intro.accepts_lookup(&stop);
                    if !scanning && !looking {
                        return;
                    }
                    if looking {
                        sr.intro.lookup = None;
                        sr.intro.mark = Some(Arc::clone(&mark));
                    }
                    if sr.intro.mark.as_ref().map(|m| &m.id) != Some(&mark.id) {
                        return;
                    }
                    log::info!("intro: {} -> {found:?}", path.display());
                    let apply = found.is_some()
                        && open.as_deref() == Some(path.as_path())
                        && sr.intro.applied.is_none()
                        && EpisodeIdentity::read(&path).as_ref() == Ok(&episode);
                    sr.intro.record_result(episode, &mark.id, found);
                    apply.then_some(found).flatten()
                };
                if let Some(found) = apply {
                    self.intro_apply(found);
                }
            }
            Event::ScanDone { stop, found, total }
                if self.series.borrow().intro.accepts_scan(&stop) =>
            {
                self.series.borrow_mut().intro.scan = None;
                // A new or unreadable file may have been outside the scan's results.
                self.intro_lookup();
                log::info!("intro: found in {found} of {total} other episodes");
                if total > 0 {
                    self.osd(
                        move || {
                            i18n::text_with(
                                Key::IntroFoundIn,
                                &[("found", &found.to_string()), ("total", &total.to_string())],
                            )
                        },
                        theme::OSD_HOLD,
                    );
                } else {
                    self.osd(|| i18n::text(Key::IntroMarked).to_owned(), theme::OSD_HOLD);
                }
            }
            Event::NoMark(stop) if self.series.borrow().intro.accepts_lookup(&stop) => {
                self.series.borrow_mut().intro.lookup = None;
            }
            _ => {}
        }
    }
}

/// The scan thread: marks the stretch, then searches the other files of the folder.
fn scan(
    events: &Arc<crate::app::controller::Bridge>,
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
