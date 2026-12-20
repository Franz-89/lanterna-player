//! "Mark the intro": the user marks where the opening starts and ends in one episode, the core
//! fingerprints that stretch, and the same sound is looked for in the other episodes of the folder.
//! A found intro joins the skip button of the chapters (chapters win when a file has both).

use crate::app::App;
use crate::menus::menu::IntroMenu;
use crate::strings::{self, Key};
use crate::video::engine::CoreEvent;
use lanterna_core::library::playlist::FolderPlaylist;
use lanterna_core::media::chapters::{ChapterKind, SkipSegment};
use lanterna_core::media::formats::MediaKind;
use lanterna_core::media::intro::{
    self, Found, IntroError, IntroMark, MAX_MARK_SECONDS, MIN_MARK_SECONDS, MarkInfo,
};
use lanterna_core::speech::source::audio_stream_index;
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
        mark: Arc<IntroMark>,
        start: f64,
        end: f64,
    },
    /// The mark could not be made.
    MarkFailed(Arc<AtomicBool>, IntroError),
    /// One episode was searched for a mark made in the folder.
    Searched {
        stop: Arc<AtomicBool>,
        path: PathBuf,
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
    /// What searches found so far for the mark, by file.
    results: HashMap<PathBuf, Option<Found>>,
    /// Marking and then searching the folder: stopped when the folder changes or the mark is cleared.
    scan: Option<Arc<AtomicBool>>,
    /// Looking for the intro in the open file.
    lookup: Option<Arc<AtomicBool>>,
    /// The intro joined to the skip button of the open file.
    applied: Option<Found>,
}

impl IntroState {
    fn stop_all(&mut self) {
        for stop in [self.scan.take(), self.lookup.take()].into_iter().flatten() {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

fn notify(events: &crate::video::engine::Events, event: Event) {
    events.push(CoreEvent::Intro(event));
}

impl App {
    fn intro_dir(&self) -> PathBuf {
        self.speech.dirs.data.join("intro")
    }

    /// The open file when its sound can be fingerprinted: a local video with an audio track.
    fn intro_file(&self) -> Option<PathBuf> {
        let info = self.info.as_ref()?;
        let local = Path::new(&info.path).is_absolute();
        (self.has_media
            && !self.loading
            && !self.win.audio
            && !self.cast_active()
            && local
            && info.kind == MediaKind::Video
            && !info.insta360_preview
            && audio_stream_index(&info.tracks, self.st.audio_track).is_some())
        .then(|| PathBuf::from(&info.path))
    }

    pub(crate) fn intro_menu_state(&self) -> IntroMenu {
        let file = self.intro_file();
        let intro = &self.series.intro;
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
    pub(crate) fn intro_loaded(&mut self) {
        self.series.intro.applied = None;
        if let Some(stop) = self.series.intro.lookup.take() {
            stop.store(true, Ordering::Relaxed);
        }
        let Some(path) = self.intro_file() else {
            return;
        };
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        if self.series.intro.folder.as_ref() != Some(&folder) {
            self.series.intro.stop_all();
            self.series.intro = IntroState {
                folder: Some(folder.clone()),
                ..IntroState::default()
            };
        }
        if self
            .series
            .skip
            .segments()
            .iter()
            .any(|s| s.kind == ChapterKind::Intro)
        {
            return;
        }
        if let Some(found) = self.series.intro.results.get(&path).copied() {
            if let Some(found) = found {
                self.intro_apply(found);
            }
            return;
        }
        // While a mark is being made the disk still holds the old one: the scan covers this file.
        if self.series.intro.scan.is_some() && self.series.intro.mark.is_none() {
            return;
        }
        let Some(ffmpeg) = crate::speech::procs::bundled_ffmpeg().filter(|p| p.is_file()) else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        self.series.intro.lookup = Some(Arc::clone(&stop));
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
                    Ok(found) => notify(
                        &events,
                        Event::Searched {
                            stop,
                            path,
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
            log::warn!("intro: cannot start the search: {e}");
        }
    }

    /// The skip ranges were rebuilt: joins the intro known for `path` again.
    pub(super) fn intro_reapply(&mut self, path: &Path) {
        self.series.intro.applied = None;
        if let Some(found) = self.series.intro.results.get(path).copied().flatten() {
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
                Some(path) == self.intro_file().as_ref() && self.st.position > *start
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
        self.series.intro.pending = Some((path, start));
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
        let Some(path) = self.intro_file() else {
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
        let track = info
            .tracks
            .iter()
            .find(|t| Some(t.id) == self.st.audio_track);
        let Some(audio_index) = audio_stream_index(&info.tracks, self.st.audio_track) else {
            return;
        };
        let mark_info = MarkInfo {
            audio_index,
            language: track.and_then(|t| t.lang.clone()),
            episode_seconds: info.duration,
        };
        self.series.intro.stop_all();
        let stop = Arc::new(AtomicBool::new(false));
        self.series.intro.scan = Some(Arc::clone(&stop));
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
        self.series.intro.stop_all();
        self.series.intro = IntroState {
            folder: Some(folder.clone()),
            ..IntroState::default()
        };
        intro::clear_mark(&self.intro_dir(), &folder);
        log::info!("intro: mark of {} cleared", folder.display());
        // The segment came from the mark: rebuild the skip ranges from the chapters alone.
        self.series_rebuild_skip();
        self.osd(Key::IntroCleared);
    }

    pub(crate) fn on_intro_event(&mut self, event: Event) {
        let current = self.info.as_ref().map(|i| PathBuf::from(&i.path));
        let is_scan = |s: &Self, stop: &Arc<AtomicBool>| {
            s.series
                .intro
                .scan
                .as_ref()
                .is_some_and(|c| Arc::ptr_eq(c, stop))
        };
        match event {
            Event::Marked {
                stop,
                path,
                mark,
                start,
                end,
            } if is_scan(self, &stop) => {
                log::info!(
                    "intro: marked {start:.1}-{end:.1} s, {} hashes; searching the other episodes",
                    mark.hash_count()
                );
                self.series.intro.mark = Some(mark);
                self.series.intro.results.clear();
                self.series.intro.results.insert(
                    path.clone(),
                    Some(Found {
                        start,
                        end,
                        votes: 0,
                        partial: false,
                    }),
                );
                if current.as_ref() == Some(&path) {
                    self.series_rebuild_skip();
                }
                self.osd(Key::IntroSearching);
            }
            Event::MarkFailed(stop, error) if is_scan(self, &stop) => {
                self.series.intro.scan = None;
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
                mark,
                found,
            } => {
                let scanning = is_scan(self, &stop);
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
                self.series.intro.results.insert(path.clone(), found);
                if let Some(found) = found
                    && current.as_ref() == Some(&path)
                    && self.series.intro.applied.is_none()
                {
                    self.intro_apply(found);
                }
            }
            Event::ScanDone { stop, found, total } if is_scan(self, &stop) => {
                self.series.intro.scan = None;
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
    let mark = match intro::mark_file(ffmpeg, path, start, end, info, stop) {
        Ok(mark) => Arc::new(mark),
        Err(IntroError::Cancelled) => return,
        Err(e) => {
            notify(events, Event::MarkFailed(Arc::clone(stop), e));
            return;
        }
    };
    let Some(folder) = path.parent() else {
        return;
    };
    if let Err(e) = intro::save_mark(dir, folder, &mark) {
        notify(events, Event::MarkFailed(Arc::clone(stop), e));
        return;
    }
    intro::remember_marked(dir, path, &mark, start, end);
    notify(
        events,
        Event::Marked {
            stop: Arc::clone(stop),
            path: path.to_path_buf(),
            mark: Arc::clone(&mark),
            start,
            end,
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
            Ok(found) => {
                found_count += usize::from(found.is_some());
                notify(
                    events,
                    Event::Searched {
                        stop: Arc::clone(stop),
                        path: other,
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
