//! "Mark the intro": the user marks where the opening starts and ends in one episode, the core
//! fingerprints that stretch, and the same sound is looked for in the other episodes of the folder.
//! A found intro joins the skip button of the chapters (chapters win when a file has both).

use crate::app::App;
use crate::menus::menu::IntroMenu;
use crate::strings::{self, Key};
use crate::video::engine::CoreEvent;
use lanterna_core::MediaProfile;
use lanterna_core::media::chapters::{ChapterKind, SkipSegment};
use lanterna_core::media::intro::session::{
    ClearOutcome, DiskScanner, IntroReport, IntroSession, LookupStart, MarkRefusal,
};
use lanterna_core::media::intro::{Found, IntroError, MarkInfo};
use lanterna_core::media::tracks::Track;
use lanterna_core::subtitles::source::{has_audio, selected_audio_stream};
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

impl App {
    fn intro_dir(&self) -> PathBuf {
        self.speech.dirs().data.join("intro")
    }

    /// The session of this window, made on first use.
    fn intro_session(&mut self) -> IntroSession {
        if let Some(session) = &self.series.intro.session {
            return session.clone();
        }
        let scanner = DiskScanner::new(self.intro_dir(), crate::speech::procs::bundled_ffmpeg);
        let events = Arc::clone(&self.events);
        let session = IntroSession::new(
            Arc::new(scanner),
            Arc::new(move |report| events.push(CoreEvent::Intro(report))),
        );
        self.series.intro.session = Some(session.clone());
        session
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
        let session = self.series.intro.session.as_ref();
        let start_at = file
            .and_then(|file| session.map(|s| s.pending_start(file)))
            .flatten();
        IntroMenu {
            can_mark: file.is_some(),
            start_at,
            has_mark: start_at.is_some() || session.is_some_and(IntroSession::has_mark),
        }
    }

    /// A new file opened: its intro comes from the series' mark, unless its chapters have one.
    pub(crate) fn intro_loaded(&mut self) {
        let folder = self
            .intro_source()
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        let source = self.intro_source().map(Path::to_path_buf);
        let session = self.intro_session();
        session.set_folder(folder);
        session.stop_lookup();
        // A file opened again may have been replaced: a worker reads its identity anew.
        if let Some(path) = source {
            session.forget_identity(&path);
        }
        let intro = &mut self.series.intro;
        intro.applied = None;
        intro.looked_up = None;
        self.intro_lookup();
    }

    pub(crate) fn intro_closed(&mut self) {
        if let Some(session) = self.series.intro.session.take() {
            session.close();
        }
        self.series.intro = IntroState::default();
    }

    fn intro_lookup(&mut self) {
        let Some(path) = self.intro_file().map(Path::to_path_buf) else {
            return;
        };
        let session = self.intro_session();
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
        // A known answer is applied; a folder scan that is going reports this file itself.
        if let LookupStart::Known(Some(found)) = session.lookup(&path, true) {
            self.intro_apply(found);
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
        let known = self
            .series
            .intro
            .session
            .as_ref()
            .and_then(|s| s.known_result(path))
            .flatten();
        if let Some(found) = known {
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
        let position = self.watched_position();
        let waiting = self
            .intro_file()
            .zip(self.series.intro.session.as_ref())
            .and_then(|(file, session)| session.pending_start(file))
            .is_some_and(|start| position > start);
        if waiting {
            self.mark_intro_end();
        } else {
            self.mark_intro_start();
        }
    }

    pub(crate) fn mark_intro_start(&mut self) {
        let Some(path) = self.intro_file().map(Path::to_path_buf) else {
            self.osd(crate::controls::osd::Osd::warning(Key::IntroUnavailable));
            return;
        };
        let start = self.watched_position().max(0.0);
        log::info!("intro: start marked at {start:.1} s");
        self.intro_session().set_start(&path, start);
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
        let Some(info) = self.info.as_ref() else {
            return;
        };
        let mark_info = MarkInfo {
            audio_index,
            language: track.lang.clone(),
            episode_seconds: info.duration,
        };
        let path = path.to_path_buf();
        let end = self.watched_position();
        match self.intro_session().finish_mark(&path, end, mark_info) {
            Ok(_) => {
                log::info!("intro: marking up to {end:.1} s of {}", path.display());
                self.osd(Key::IntroLearning);
            }
            Err(MarkRefusal::NoStart) => self.osd(Key::IntroNoStart),
            Err(MarkRefusal::BadRange) => {
                self.osd(crate::controls::osd::Osd::warning(Key::IntroBadRange));
            }
            Err(MarkRefusal::Unavailable) => {
                self.osd(crate::controls::osd::Osd::error(Key::SpeechErrorFfmpeg));
            }
            Err(MarkRefusal::CannotStart) => {
                self.osd(crate::controls::osd::Osd::error(Key::IntroFailed));
            }
        }
    }

    /// Forgets the mark of the series, the answers kept for it and the intro offered now.
    pub(crate) fn clear_intro(&mut self) {
        let Some(path) = self.info.as_ref().map(|i| PathBuf::from(&i.path)) else {
            return;
        };
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        match self.intro_session().clear(&folder) {
            ClearOutcome::Failed { mark_changed } => {
                self.series.intro.looked_up = None;
                if mark_changed {
                    self.series_rebuild_skip();
                }
                self.intro_lookup();
            }
            ClearOutcome::Cleared => {
                self.series.intro.applied = None;
                self.series.intro.looked_up = Some(path);
                // The segment came from the mark: rebuild the skip ranges from the chapters alone.
                self.series_rebuild_skip();
                self.osd(Key::IntroCleared);
            }
        }
    }

    pub(crate) fn on_intro_event(&mut self, event: Event) {
        let live = |app: &Self, run: u64| {
            app.series
                .intro
                .session
                .as_ref()
                .is_some_and(|s| s.is_live(run))
        };
        match event {
            Event::Marked {
                run,
                path,
                found,
                hashes,
            } if live(self, run) => {
                log::info!(
                    "intro: marked {:.1}-{:.1} s of {}, {hashes} hashes; searching the other episodes",
                    found.start,
                    found.end,
                    path.display(),
                );
                self.series_rebuild_skip();
                self.osd(Key::IntroSearching);
            }
            Event::MarkFailed { run, error } if live(self, run) => {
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
                run, path, found, ..
            } if live(self, run) => {
                log::info!("intro: {} -> {found:?}", path.display());
                // The answer is recorded by the session; it is offered only for the file that is
                // open now (the worker checked that the file still had the identity it searched).
                if let Some(found) = found
                    && self.intro_file() == Some(path.as_path())
                    && self.series.intro.applied.is_none()
                {
                    self.intro_apply(found);
                }
            }
            Event::ScanDone { run, found, total } if live(self, run) => {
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
            _ => {}
        }
    }
}
