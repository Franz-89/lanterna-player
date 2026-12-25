//! The intro found by sound in the open file: when it is looked up, and how the answer joins the skip
//! button. The mark, the answers kept and the workers are the [`IntroSession`]'s.

use super::{Effect, Facts, Notice, SeriesSession, notice};
use crate::engine::player::MediaInfo;
use crate::media::chapters::{ChapterKind, SkipSegment};
use crate::media::intro::session::{ClearOutcome, IntroReport, IntroSession, LookupStart};
use crate::media::intro::{Found, MarkInfo};
use crate::media::profile::MediaProfile;
use crate::media::skip::SkipTracker;
use crate::menu::IntroMenu;
use crate::subtitles::source::{has_audio, selected_audio_stream};
use std::path::{Path, PathBuf};

/// An open file whose sound can be fingerprinted.
#[derive(Debug, Clone, PartialEq)]
pub struct IntroFile {
    pub path: PathBuf,
    pub duration: f64,
    /// The selected audio track; `None` until the player reports it.
    pub audio: Option<MarkAudio>,
}

/// The audio track a mark is made on: its number among the file's own audio streams and its language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkAudio {
    pub index: u32,
    pub language: Option<String>,
}

/// The open file as the intro search needs it: a local video with sound of its own, not a low-resolution
/// preview. `audio_track` is the track the player has selected.
pub fn intro_file(info: &MediaInfo, audio_track: Option<i64>) -> Option<IntroFile> {
    let path = Path::new(&info.path);
    let fits = path.is_absolute()
        && MediaProfile::for_info(info).series
        && !info.insta360_preview
        && has_audio(&info.tracks);
    fits.then(|| IntroFile {
        path: path.to_path_buf(),
        duration: info.duration,
        audio: selected_audio_stream(&info.tracks, audio_track).map(|(index, track)| MarkAudio {
            index,
            language: track.lang.clone(),
        }),
    })
}

/// The file and its audio track when it can be searched or marked now.
fn searchable<'a>(
    file: Option<&'a IntroFile>,
    f: &Facts,
) -> Option<(&'a IntroFile, &'a MarkAudio)> {
    let file = file.filter(|_| f.has_media && !f.loading && !f.casting)?;
    Some((file, file.audio.as_ref()?))
}

#[derive(Default)]
pub(super) struct IntroState {
    session: Option<IntroSession>,
    /// The open file.
    path: Option<PathBuf>,
    /// The open file has series features: only then it can have an intro.
    series: bool,
    /// An intro found by sound is on the skip button of the open file.
    applied: bool,
    /// The intro of the open file was looked up, or is not to be.
    looked_up: bool,
}

impl<L: Copy + PartialEq> SeriesSession<L> {
    /// Gives this window what searches and keeps the marks, once, before the first file. The reports of
    /// `session` come back through [`Self::intro_reported`], on the thread that owns this object.
    pub fn attach_intro(&mut self, session: IntroSession) {
        self.intro.session = Some(session);
    }

    pub(super) fn is_open_path(&self, path: &Path) -> bool {
        self.intro.path.as_deref() == Some(path)
    }

    pub(super) fn intro_loaded(
        &mut self,
        path: &Path,
        series: bool,
        file: Option<&IntroFile>,
        f: &Facts,
    ) {
        self.intro.path = Some(path.to_path_buf());
        self.intro.series = series;
        self.intro.applied = false;
        self.intro.looked_up = false;
        let Some(session) = &self.intro.session else {
            return;
        };
        session.set_folder(file.and_then(|i| i.path.parent()).map(Path::to_path_buf));
        session.stop_lookup();
        // A file opened again may have been replaced: a worker reads its identity anew.
        session.forget_identity(path);
        self.intro_lookup(file, f);
    }

    /// Every search stops and what was learnt for the folder is dropped: no file is open, a TV takes over,
    /// the window closes.
    pub fn close_intro(&mut self) {
        if let Some(session) = &self.intro.session {
            session.close();
        }
        self.intro.applied = false;
        self.intro.looked_up = false;
    }

    /// The open file still waits for its lookup (its audio track is known only after it loaded). The app
    /// asks this before it makes an [`IntroFile`] for [`Self::intro_state_changed`]: the state ticks often.
    pub fn intro_wanted(&self) -> bool {
        self.load.is_some()
            && self.intro.series
            && self.intro.session.is_some()
            && !self.intro.looked_up
    }

    /// The playback state or the tracks changed.
    pub fn intro_state_changed(&mut self, file: Option<&IntroFile>, f: &Facts) {
        if self.intro_wanted() {
            self.intro_lookup(file, f);
        }
    }

    fn has_intro_segment(&self) -> bool {
        self.skip
            .segments()
            .iter()
            .any(|s| s.kind == ChapterKind::Intro)
    }

    fn intro_lookup(&mut self, file: Option<&IntroFile>, f: &Facts) {
        let Some((file, _)) = searchable(file, f) else {
            return;
        };
        if self.intro.path.as_ref() != Some(&file.path) {
            return;
        }
        self.intro.looked_up = true;
        if self.has_intro_segment() {
            return;
        }
        // A known answer is applied; a folder scan that is going reports this file itself.
        if let Some(session) = &self.intro.session
            && let LookupStart::Known(Some(found)) = session.lookup(&file.path, true)
        {
            self.intro_apply(found);
        }
    }

    /// Joins an intro to the skip button of the open file. A chapter intro wins.
    fn intro_apply(&mut self, found: Found) {
        if self.has_intro_segment() {
            return;
        }
        let start = found.start;
        let end = if self.duration > 0.0 {
            found.end.min(self.duration)
        } else {
            found.end
        };
        let segment = SkipSegment {
            kind: ChapterKind::Intro,
            start,
            end,
        };
        if end > start && self.skip.add_segment(segment) {
            self.intro.applied = true;
            let Found { votes, partial, .. } = found;
            log::info!("intro: offering {start:.1}-{end:.1} s (votes {votes}, partial {partial})");
        }
    }

    /// Builds the skip ranges again: the chapters, and the intro known for the open file.
    fn intro_rebuild(&mut self, f: &Facts) {
        self.skip = SkipTracker::new(self.chapters.clone(), f.skip_mode);
        self.auto_kind = None;
        self.intro.applied = false;
        let known = self
            .intro
            .session
            .as_ref()
            .zip(self.intro.path.as_ref())
            .and_then(|(session, path)| session.known_result(path))
            .flatten();
        if let Some(found) = known {
            self.intro_apply(found);
        }
        self.hide_prompts();
    }

    /// What the "Series intro" menu shows.
    pub fn intro_menu(&self, file: Option<&IntroFile>, f: &Facts) -> IntroMenu {
        let file = searchable(file, f).map(|(file, _)| file);
        let session = self.intro.session.as_ref();
        let start_at = file
            .zip(session)
            .and_then(|(file, session)| session.pending_start(&file.path));
        IntroMenu {
            can_mark: file.is_some(),
            start_at,
            has_mark: start_at.is_some() || session.is_some_and(IntroSession::has_mark),
        }
    }

    /// The mark key: the first press marks where the intro starts, the second where it ends. `position` is
    /// where the user is watching.
    pub fn mark_intro(
        &mut self,
        file: Option<&IntroFile>,
        position: f64,
        f: &Facts,
    ) -> Vec<Effect<L>> {
        let start = self.intro_menu(file, f).start_at;
        if start.is_some_and(|start| position > start) {
            self.mark_intro_end(file, position, f)
        } else {
            self.mark_intro_start(file, position, f)
        }
    }

    pub fn mark_intro_start(
        &mut self,
        file: Option<&IntroFile>,
        position: f64,
        f: &Facts,
    ) -> Vec<Effect<L>> {
        let notice = match searchable(file, f).zip(self.intro.session.as_ref()) {
            Some(((file, _), session)) => {
                let start = position.max(0.0);
                log::info!("intro: start marked at {start:.1} s");
                session.set_start(&file.path, start);
                Notice::IntroStartSet(start)
            }
            None => Notice::IntroUnavailable,
        };
        self.notice(notice);
        self.take()
    }

    pub fn mark_intro_end(
        &mut self,
        file: Option<&IntroFile>,
        position: f64,
        f: &Facts,
    ) -> Vec<Effect<L>> {
        let notice = match searchable(file, f).zip(self.intro.session.as_ref()) {
            Some(((file, audio), session)) => {
                let info = MarkInfo {
                    audio_index: audio.index,
                    language: audio.language.clone(),
                    episode_seconds: file.duration,
                };
                match session.finish_mark(&file.path, position, info) {
                    Ok(_) => {
                        let path = file.path.display();
                        log::info!("intro: marking up to {position:.1} s of {path}");
                        Notice::IntroLearning
                    }
                    Err(refusal) => refusal.into(),
                }
            }
            None => Notice::IntroUnavailable,
        };
        self.notice(notice);
        self.take()
    }

    /// Forgets the mark of the series, the answers kept for it and the intro offered now.
    pub fn clear_intro(&mut self, file: Option<&IntroFile>, f: &Facts) -> Vec<Effect<L>> {
        let Some((session, path)) = self
            .intro
            .session
            .as_ref()
            .zip(self.intro.path.as_ref())
            .filter(|_| self.load.is_some())
        else {
            return Vec::new();
        };
        match session.clear(path.parent().unwrap_or(Path::new(""))) {
            ClearOutcome::Failed { mark_changed } => {
                self.intro.looked_up = false;
                if mark_changed {
                    self.intro_rebuild(f);
                }
                self.intro_lookup(file, f);
            }
            ClearOutcome::Cleared => {
                self.intro.looked_up = true;
                // The segment came from the mark: the skip ranges are the chapters' alone again.
                self.intro_rebuild(f);
                self.notice(Notice::IntroCleared);
            }
        }
        self.take()
    }

    /// A report of the intro session arrived. One of a run that was cancelled or replaced is dropped.
    pub fn intro_reported(
        &mut self,
        report: IntroReport,
        file: Option<&IntroFile>,
        f: &Facts,
    ) -> Vec<Effect<L>> {
        let session = self.intro.session.as_ref();
        if !session.is_some_and(|s| s.is_live(report.run())) {
            return Vec::new();
        }
        match report {
            IntroReport::Marked {
                path,
                found: Found { start, end, .. },
                hashes,
                ..
            } => {
                let path = path.display();
                log::info!("intro: marked {start:.1}-{end:.1} s of {path}, {hashes} hashes");
                self.intro_rebuild(f);
                self.notice(Notice::IntroSearching);
            }
            IntroReport::MarkFailed { error, .. } => {
                log::warn!("intro: marking failed: {error}");
                self.intro_lookup(file, f);
                self.notice(notice::mark_failed(&error));
            }
            IntroReport::Searched { path, found, .. } => {
                log::info!("intro: {} -> {found:?}", path.display());
                // The session keeps the answer; it is offered only for the file that is open now.
                let open = searchable(file, f).is_some_and(|(file, _)| file.path == path)
                    && self.intro.path.as_ref() == Some(&path);
                if let Some(found) = found.filter(|_| open && !self.intro.applied) {
                    self.intro_apply(found);
                }
            }
            IntroReport::ScanDone { found, total, .. } => {
                log::info!("intro: found in {found} of {total} other episodes");
                // A new or unreadable file may have been outside the scan's results.
                self.intro_lookup(file, f);
                self.notice(if total > 0 {
                    Notice::IntroFoundIn { found, total }
                } else {
                    Notice::IntroMarked
                });
            }
            IntroReport::NoMark { .. } => {}
        }
        self.take()
    }
}
