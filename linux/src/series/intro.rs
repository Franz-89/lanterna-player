//! "Mark the intro": the user marks where the opening starts and ends in one episode, the core
//! fingerprints that stretch, and the same sound is looked for in the other episodes of the folder.
//! A found intro joins the skip button of the chapters (chapters win when a file has both).
//! Same behaviour as `windows/src/series/intro.rs`. The work runs on worker threads at a low
//! priority and reports through the controller's bridge.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use lanterna_core::MediaProfile;
use lanterna_core::media::chapters::{ChapterKind, SkipSegment};
use lanterna_core::media::intro::session::{
    ClearOutcome, DiskScanner, IntroReport, IntroSession, LookupStart, MarkRefusal,
};
use lanterna_core::media::intro::{Found, IntroError, MarkInfo};
use lanterna_core::speech::source::{has_audio, selected_audio_stream};

use crate::app::controller::Raw;
use crate::app::state::Inner;
use crate::i18n::{self, Key};
use crate::menus::IntroMenu;
use crate::theme;

/// What the intro worker threads tell the window.
pub(crate) type Event = IntroReport;

/// What the window keeps about the intro of the series in the open folder; the rest (the mark,
/// the answers, the workers) is the core's session.
#[derive(Default)]
pub(crate) struct IntroState {
    session: Option<IntroSession>,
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

    /// The session of this window, made on first use. Its workers run at a low priority and
    /// report through the controller's bridge.
    fn intro_session(&self) -> IntroSession {
        if let Some(session) = &self.series.borrow().intro.session {
            return session.clone();
        }
        let scanner = DiskScanner::new(self.intro_dir(), crate::cast::find_ffmpeg())
            .with_thread_hook(lower_priority);
        let bridge = self.controller.bridge();
        let session = IntroSession::new(
            Arc::new(scanner),
            Arc::new(move |report| bridge.push(Raw::Intro(report))),
        );
        self.series.borrow_mut().intro.session = Some(session.clone());
        session
    }

    pub(crate) fn intro_menu_state(&self) -> IntroMenu {
        let file = self.intro_audio().map(|s| s.path);
        let sr = self.series.borrow();
        let session = sr.intro.session.as_ref();
        let start_at = file
            .as_deref()
            .and_then(|file| session.map(|s| s.pending_start(file)))
            .flatten();
        IntroMenu {
            can_mark: file.is_some(),
            start_at,
            has_mark: start_at.is_some() || session.is_some_and(IntroSession::has_mark),
        }
    }

    /// A new file opened: its intro comes from the series' mark, unless its chapters have one.
    pub(crate) fn intro_loaded(self: &Rc<Self>) {
        let folder = self.intro_folder_of_open_file();
        let session = self.intro_session();
        session.set_folder(folder);
        session.stop_lookup();
        // A file opened again may have been replaced: a worker reads its identity anew.
        if let Some(info) = self.controller.media() {
            session.forget_identity(Path::new(&info.path));
        }
        {
            let mut sr = self.series.borrow_mut();
            sr.intro.applied = None;
            sr.intro.looked_up = None;
        }
        self.intro_lookup();
    }

    /// Nothing is open any more, the window closes or a cast starts: every worker stops (its
    /// ffmpeg is killed by the core) and what was learnt for the folder is dropped.
    pub(crate) fn intro_closed(&self) {
        let mut sr = self.series.borrow_mut();
        if let Some(session) = sr.intro.session.take() {
            session.close();
        }
        sr.intro = IntroState::default();
    }

    fn intro_lookup(self: &Rc<Self>) {
        let Some(path) = self.intro_audio().map(|s| s.path) else {
            return;
        };
        let session = self.intro_session();
        {
            let mut sr = self.series.borrow_mut();
            sr.intro.looked_up = Some(path.clone());
            if sr
                .skip
                .segments()
                .iter()
                .any(|s| s.kind == ChapterKind::Intro)
            {
                return;
            }
        }
        // A known answer is applied; a folder scan that is going reports this file itself.
        if let LookupStart::Known(Some(found)) = session.lookup(&path, true) {
            self.intro_apply(found);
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
            sr.intro
                .session
                .as_ref()
                .and_then(|s| s.known_result(path))
                .flatten()
        };
        if let Some(found) = found {
            self.intro_apply(found);
        }
    }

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
        let waiting = file
            .zip(self.series.borrow().intro.session.clone())
            .and_then(|(file, session)| session.pending_start(&file))
            .is_some_and(|start| position > start);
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
        self.intro_session().set_start(&source.path, start);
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
        let end = self.controller.state().position;
        let mark_info = MarkInfo {
            audio_index: source.audio_index,
            language: source.language,
            episode_seconds: source.duration,
        };
        match self
            .intro_session()
            .finish_mark(&source.path, end, mark_info)
        {
            Ok(_) => {
                log::info!(
                    "intro: marking up to {end:.1} s of {}",
                    source.path.display()
                );
                self.osd(
                    || i18n::text(Key::IntroLearning).to_owned(),
                    theme::OSD_HOLD,
                );
            }
            Err(MarkRefusal::NoStart) => {
                self.osd(|| i18n::text(Key::IntroNoStart).to_owned(), theme::OSD_HOLD);
            }
            Err(MarkRefusal::BadRange) => {
                self.osd_warning(|| i18n::text(Key::IntroBadRange).to_owned());
            }
            Err(MarkRefusal::Unavailable) => {
                self.osd_error(|| i18n::text(Key::SpeechErrorFfmpeg).to_owned());
            }
            Err(MarkRefusal::CannotStart) => {
                self.osd_error(|| i18n::text(Key::IntroFailed).to_owned());
            }
        }
    }

    /// Forgets the mark of the series, the answers kept for it and the intro offered now.
    pub(crate) fn clear_intro(self: &Rc<Self>) {
        let Some(path) = self.controller.media().map(|i| PathBuf::from(i.path)) else {
            return;
        };
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        match self.intro_session().clear(&folder) {
            ClearOutcome::Failed { mark_changed } => {
                self.series.borrow_mut().intro.looked_up = None;
                if mark_changed {
                    self.series_rebuild_skip();
                }
                self.intro_lookup();
            }
            ClearOutcome::Cleared => {
                {
                    let mut sr = self.series.borrow_mut();
                    sr.intro.applied = None;
                    sr.intro.looked_up = Some(path);
                }
                // The segment came from the mark: rebuild the skip ranges from the chapters alone.
                self.series_rebuild_skip();
                self.osd(|| i18n::text(Key::IntroCleared).to_owned(), theme::OSD_HOLD);
            }
        }
    }

    pub(crate) fn on_intro_event(self: &Rc<Self>, event: Event) {
        let run = match &event {
            Event::Marked { run, .. }
            | Event::MarkFailed { run, .. }
            | Event::Searched { run, .. }
            | Event::ScanDone { run, .. }
            | Event::NoMark { run, .. } => *run,
        };
        let live = self
            .series
            .borrow()
            .intro
            .session
            .as_ref()
            .is_some_and(|s| s.is_live(run));
        if !live {
            return;
        }
        match event {
            Event::Marked {
                path,
                found,
                hashes,
                ..
            } => {
                log::info!(
                    "intro: marked {:.1}-{:.1} s of {}, {hashes} hashes; searching the other episodes",
                    found.start,
                    found.end,
                    path.display(),
                );
                self.series_rebuild_skip();
                self.osd(
                    || i18n::text(Key::IntroSearching).to_owned(),
                    theme::OSD_HOLD,
                );
            }
            Event::MarkFailed { error, .. } => {
                self.intro_lookup();
                log::warn!("intro: marking failed: {error}");
                let key = match error {
                    IntroError::BadRange => Key::IntroBadRange,
                    IntroError::TooQuiet => Key::IntroTooQuiet,
                    _ => Key::IntroFailed,
                };
                self.osd_warning(move || i18n::text(key).to_owned());
            }
            Event::Searched { path, found, .. } => {
                log::info!("intro: {} -> {found:?}", path.display());
                // The answer is recorded by the session; it is offered only for the file that is
                // open now (the worker checked that the file still had the identity it searched).
                let open = self.intro_audio().map(|s| s.path);
                let apply = found.filter(|_| {
                    open.as_deref() == Some(path.as_path())
                        && self.series.borrow().intro.applied.is_none()
                });
                if let Some(found) = apply {
                    self.intro_apply(found);
                }
            }
            Event::ScanDone { found, total, .. } => {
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
            Event::NoMark { .. } => {}
        }
    }
}
