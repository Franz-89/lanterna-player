//! Translating subtitles on the application side: the menu entry, the run (its thread lives in
//! `speech/translate.rs`) and the translated track in mpv. Like the generation, everything here
//! is quick; the work runs on its own threads and only sends events.

mod types;

pub(crate) use types::*;

use self::types::Follow;
use self::types::Run;
use self::types::TrackState;
use self::types::accept_calibration;
use self::types::failure_message;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use lanterna_core::speech::lang;
use lanterna_core::speech::translate_worker::{self, Source};
use lanterna_core::{MediaInfo, Player, TrackKind};

use crate::app::App;
use crate::menus::menu::{TranslateMenu, TranslateRun};
use crate::speech::auto::FollowAction;
use crate::speech::gpu::Hardware;
use crate::speech::logic::{self, TranslateAvail};
use crate::speech::platform::{Handle, TranslationConfig, WindowsPlatform};
use crate::speech::{SpeechEvent, TFail, TOutcome, TPhase, TranslateEvent};
use crate::strings::{self, Key};
use crate::video::engine::CoreEvent;

/// The source survives selection of a partially translated track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SubtitleSource {
    Track(i64),
    Generated(String),
    Setup,
}

/// A translation request that arrived before the background hardware probe finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingRequest {
    pub path: String,
    pub target: String,
    pub source: SubtitleSource,
    pub silent: bool,
    pub announce: bool,
    pub force_calibration: bool,
    /// The file load it was made under: a later load makes it stale even while `info` still names the old file.
    pub file: u64,
}

pub(super) use lanterna_core::speech::source::resolve_track_source as resolve_source;

/// The track title: `Italian (translated)`.
pub(super) fn track_title(target: &str) -> String {
    let name = strings::language_name(target).map_or_else(|| target.to_uppercase(), str::to_string);
    strings::text_with(Key::TranslationTrackTitle, &[("language", &name)])
}

impl App {
    /// The language subtitles are translated into: the preferred subtitle language, else the interface's.
    pub(super) fn translation_target(&self) -> String {
        logic::translation_target(
            &self.settings.subtitle_languages,
            strings::language().code(),
        )
    }

    pub(super) fn translation_present(&self) -> bool {
        self.translate
            .track
            .as_ref()
            .is_some_and(|t| t.adding || t.id.is_some())
    }

    pub(super) fn translated_id(&self) -> Option<i64> {
        self.translate.track.as_ref()?.id
    }

    pub(crate) fn translation_original(&self) -> Option<i64> {
        if !self.selected_is_translated() {
            return None;
        }
        match self.translate.track.as_ref()?.original.as_ref()? {
            SubtitleSource::Track(id) => Some(*id),
            SubtitleSource::Generated(key) if self.speech_track_key().as_ref() == Some(key) => {
                self.speech_track_id()
            }
            _ => None,
        }
    }

    pub(super) fn translate_session(&self) -> Option<u64> {
        self.translate.run.as_ref().map(|r| r.session)
    }

    pub(super) fn selected_subtitle(&self) -> Option<&lanterna_core::Track> {
        let id = self.st.subtitle_track?;
        self.info
            .as_ref()?
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Subtitle && t.id == id)
    }

    fn selected_is_generated(&self) -> bool {
        self.speech_track_id().is_some() && self.speech_track_id() == self.st.subtitle_track
    }

    fn selected_is_translated(&self) -> bool {
        self.translate
            .track
            .as_ref()
            .is_some_and(|t| t.id.is_some() && t.id == self.st.subtitle_track)
    }

    fn translate_avail(&self, target: &str) -> TranslateAvail {
        let spoken = if self.selected_is_translated() {
            self.translate.target.clone()
        } else if self.selected_is_generated() {
            self.speech_language()
        } else {
            self.selected_subtitle().and_then(|t| t.lang.clone())
        };
        logic::translate_avail(self.selected_subtitle(), spoken.as_deref(), target)
    }

    pub(crate) fn translate_menu_state(&self) -> TranslateMenu {
        let target = self.translation_target();
        let run = match self.translate.run.as_ref() {
            None => TranslateRun::Idle,
            Some(r) if r.phase == TPhase::Downloading => TranslateRun::Downloading(r.percent),
            Some(r) => TranslateRun::Translating(r.percent),
        };
        let avail = if self.cast_active() || !self.has_media {
            TranslateAvail::NoSubtitle
        } else {
            self.translate_avail(&target)
        };
        let language =
            strings::language_name(&target).map_or_else(|| target.to_uppercase(), str::to_string);
        TranslateMenu {
            run,
            language,
            avail,
        }
    }

    pub(crate) fn translate_toggle(&mut self) {
        if self.translate.run.is_some() {
            self.translate_cancel(true);
        } else {
            self.translate_start();
        }
    }

    fn translate_start(&mut self) {
        if self.shutting_down || self.cast_active() || self.translate.run.is_some() {
            return;
        }
        let target = self.translation_target();
        if self.translate_avail(&target) != TranslateAvail::Ready {
            return;
        }
        // The generated track is followed as it grows; any other is read once. The tag that tells the
        // translations of a file apart is the cache key of the generated entry itself, so that another
        // spoken language or audio track makes another translation.
        if let Some(source) = self.subtitle_source() {
            self.translate_launch(target, source);
        }
    }

    pub(super) fn subtitle_source(&self) -> Option<SubtitleSource> {
        if self.selected_is_generated() {
            self.speech_track_key().map(SubtitleSource::Generated)
        } else {
            self.st.subtitle_track.map(SubtitleSource::Track)
        }
    }

    /// Starts again on the generated text of `follow`, after the generation made more of it.
    fn translate_follow(&mut self, follow: Follow) {
        if self.shutting_down
            || self.cast_active()
            || self.translate.run.is_some()
            || self.info.as_ref().is_none_or(|i| i.path != follow.path)
        {
            return;
        }
        let target = self
            .translate
            .target
            .clone()
            .unwrap_or_else(|| self.translation_target());
        if follow.automatic {
            match self.auto_follow() {
                FollowAction::Retry => self.translate.follow = Some(follow),
                FollowAction::Start => {
                    self.auto_start(target, SubtitleSource::Generated(follow.key))
                }
                FollowAction::Drop => {}
            }
        } else {
            self.translate_launch(target, SubtitleSource::Generated(follow.key));
        }
    }

    /// The generation added text: a translation that had caught up with it goes on.
    pub(super) fn translate_generation_grew(&mut self) {
        let Some(follow) = self.translate.follow.clone() else {
            return;
        };
        if self.translate.run.is_none()
            && self.speech_track_key().as_deref() == Some(follow.key.as_str())
        {
            self.translate.follow = None;
            self.translate_follow(follow);
        }
    }

    fn translate_launch(&mut self, target: String, source: SubtitleSource) {
        self.auto_manual_start();
        self.hardware_probe();
        self.translate_begin(target, source, false, true, false);
    }

    /// Re-runs processor calibration from the settings panel without requiring a loaded film or
    /// enabling automatic translation. Replaces the saved result only once calibration finishes.
    pub(crate) fn translation_rerun_calibration(&mut self) {
        if self.shutting_down || self.translate.run.is_some() {
            return;
        }
        let target = self.translation_target();
        self.translate_begin(target, SubtitleSource::Setup, false, false, true);
    }

    /// `announce` shows the starting message; the automatic translation has its own indicator instead.
    pub(super) fn translate_begin(
        &mut self,
        target: String,
        source: SubtitleSource,
        silent: bool,
        announce: bool,
        force_calibration: bool,
    ) {
        let setup_only = source == SubtitleSource::Setup;
        let (path, duration) = match &self.info {
            Some(info) => (info.path.clone(), info.duration),
            None if setup_only => (String::new(), 0.0),
            None => return,
        };
        let Some(hardware) = self.auto.hardware.clone() else {
            self.hardware_probe();
            self.translate.queue_for_hardware(PendingRequest {
                path,
                target,
                source,
                silent,
                announce,
                force_calibration,
                file: self.auto.file_gen,
            });
            return;
        };
        let Some(ffmpeg) = super::procs::bundled_ffmpeg() else {
            return;
        };
        let Some(target_name) = lang::english_name(&target) else {
            return;
        };
        let session = self.translate.next_session;
        self.translate.next_session += 1;
        let handle = Handle::new();
        self.translate
            .position
            .store(self.st.position.to_bits(), Ordering::SeqCst);

        let config = TranslationConfig {
            session,
            silent,
            setup_only,
            choice: self.settings.translation_choice,
            hardware,
            cpu_check: self.translation_cpu_check().cloned(),
            force_calibration,
            media: PathBuf::from(&path),
            duration,
            ffmpeg,
            dirs: self.speech.dirs.clone(),
            source: Source::Generated { key: String::new() },
            source_tag: String::new(),
            target: target.clone(),
            target_name: target_name.to_string(),
            position: Arc::clone(&self.translate.position),
            handle: handle.clone(),
            save_next_to_video: self.settings.save_subtitles_next_to_video,
            feed: Arc::clone(&self.speech.feed),
        };
        if !setup_only {
            self.translate.target = Some(target);
            self.translate.original = Some(source.clone());
            self.translate.follow = None;
            if announce {
                self.osd(Key::OsdTranslateStarting);
            }
        }
        let generated = match &source {
            SubtitleSource::Generated(key) => Some(key.clone()),
            _ => None,
        };
        self.translate.run = Some(Run {
            session,
            path,
            phase: TPhase::Preparing,
            percent: 0,
            handle,
            generated,
            setup_only,
            calibrating: false,
        });
        match source {
            SubtitleSource::Generated(key) => self.translate_spawn(TranslationConfig {
                source: Source::Generated { key: key.clone() },
                source_tag: key,
                ..config
            }),
            SubtitleSource::Track(id) => self.translate_resolve_source(config, id),
            SubtitleSource::Setup => self.translate_spawn(config),
        }
    }

    /// An external or embedded track: ask the player which stream it is, then start.
    fn translate_resolve_source(&mut self, config: TranslationConfig, id: i64) {
        let session = config.session;
        // The config waits on the window thread for the answer of the player thread.
        self.translate.pending_source = Some(config);
        let (events, file) = (Arc::clone(&self.events), crate::speech::file_session());
        self.engine
            .run("find the subtitle to translate", move |p: &Player| {
                let found = resolve_source(p, id);
                events.push(CoreEvent::Speech(SpeechEvent::Translate(
                    TranslateEvent::Source {
                        session,
                        file,
                        source: found,
                    },
                )));
                Ok(())
            });
    }

    fn translate_spawn(&mut self, config: TranslationConfig) {
        let session = config.session;
        let platform = WindowsPlatform::new(Arc::clone(&self.events), self.hwnd);
        if let Err(e) = translate_worker::spawn(platform, config) {
            log::warn!("translate: cannot start the thread: {e}");
            self.translate.run = None;
            self.auto_finished(session, TOutcome::Failed(TFail::Unknown), false);
            self.osd(crate::controls::osd::Osd::error(
                Key::TranslationErrorUnknown,
            ));
        }
    }

    /// Ends the translation. `notice` shows that it was stopped.
    pub(crate) fn translate_cancel(&mut self, notice: bool) {
        self.translate.pending = None;
        self.translate.pending_source = None;
        self.translate.follow = None;
        let Some(run) = self.translate.run.take() else {
            return;
        };
        run.handle.cancel();
        if run.calibrating {
            self.refresh_settings_rows();
        }
        if notice && self.info.as_ref().is_some_and(|i| i.path == run.path) {
            self.auto_user_choice(true);
        }
        self.auto_finished(run.session, TOutcome::Cancelled, notice);
        if notice {
            let key = if run.phase == TPhase::Downloading {
                Key::OsdSpeechDownloadCancelled
            } else {
                Key::OsdTranslateStopped
            };
            self.osd(key);
        }
    }

    /// A file starts loading while the player and `info` still name the old one: what was asked, queued or
    /// being resolved for that one is stale from now on, whichever order the replies arrive in.
    pub(crate) fn translate_loading(&mut self) {
        self.auto.file_load_begins();
        let setup = self
            .translate
            .pending
            .take()
            .filter(|p| p.source == SubtitleSource::Setup);
        // A subtitle that is being resolved is looked up in the player, which is about to hold another file.
        if self.translate.pending_source.is_some() {
            self.translate_cancel(false);
        }
        self.translate.pending = setup;
    }

    /// A file was loaded: a translation belongs to the file it started on.
    pub(crate) fn translate_loaded(&mut self, info: &MediaInfo) {
        if self
            .translate
            .pending
            .as_ref()
            .is_some_and(|p| p.source != SubtitleSource::Setup && p.path != info.path)
        {
            self.translate.pending = None;
        }
        if self
            .translate
            .run
            .as_ref()
            .is_some_and(|r| r.path != info.path || self.auto_session(r.session))
        {
            self.translate_cancel(false);
        }
        // A file that was just loaded has none of the tracks added to the one before.
        if self
            .translate
            .track
            .as_ref()
            .is_some_and(|t| t.path != info.path)
        {
            self.translate.target = None;
        }
        self.translate.track = None;
        self.translate.original = None;
        if self
            .translate
            .follow
            .as_ref()
            .is_some_and(|f| f.automatic || f.path != info.path)
        {
            self.translate.follow = None;
        }
    }

    /// The playback state changed: the translation follows the position.
    pub(crate) fn translate_state(&mut self) {
        if self.translate.run.is_some() {
            self.translate
                .position
                .store(self.st.position.to_bits(), Ordering::SeqCst);
        }
    }

    /// Adds the translated subtitles as a track, or replaces it after it grew (as the generated track does).
    pub(super) fn translate_show_track(&mut self, srt: PathBuf, select: bool) {
        let Some(path) = self.info.as_ref().map(|i| i.path.clone()) else {
            return;
        };
        let mut remove: Vec<String> = Vec::new();
        // Only the first time the track goes into the player is it selected for the viewer; when it grows later,
        // the choice made meanwhile (another track, or none) stays.
        let select = select
            && !self
                .translate
                .track
                .as_ref()
                .is_some_and(|t| t.path == path && t.loaded.is_some());
        if let Some(track) = self.translate.track.as_mut().filter(|t| t.path == path) {
            track.srt = srt.clone();
            track.original = self.translate.original.clone();
            if track.adding {
                track.reload = true;
                return;
            }
            remove.extend(
                track
                    .loaded
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned()),
            );
            track.adding = true;
            track.in_flight = Some(srt.clone());
        } else {
            self.translate.track = Some(TrackState {
                path: path.clone(),
                srt: srt.clone(),
                loaded: None,
                in_flight: Some(srt.clone()),
                id: None,
                original: self.translate.original.clone(),
                adding: true,
                reload: false,
            });
        }
        let title = track_title(self.translate.target.as_deref().unwrap_or(""));
        let (events, file_session) = (Arc::clone(&self.events), crate::speech::file_session());
        let takeover = (select
            && (self.translate.run.is_none()
                || self
                    .translate_session()
                    .is_some_and(|s| self.auto_session(s))))
        .then(|| Arc::clone(&self.auto.took_over));
        self.engine.run("add translated subtitles", move |p| {
            if crate::speech::file_session() != file_session {
                return Ok(());
            }
            let file = srt.to_string_lossy().into_owned();
            remove.push(file.clone());
            let select = select && !takeover.is_some_and(|flag| flag.load(Ordering::SeqCst));
            let added = p.replace_external_subtitle(&remove, &file, &title, select);
            let id = added.as_ref().ok().copied().flatten();
            events.push(CoreEvent::Speech(SpeechEvent::Translate(
                TranslateEvent::TrackAdded {
                    path,
                    file: file_session,
                    id,
                },
            )));
            added.map(|_| ())
        });
    }

    fn translate_run_is(&self, session: u64) -> bool {
        self.translate
            .run
            .as_ref()
            .is_some_and(|r| r.session == session)
    }

    fn on_hardware(&mut self, hw: Arc<Hardware>, definitive: bool) {
        self.auto_hardware(hw, definitive);
        self.refresh_settings_rows();
        let current_path = self.info.as_ref().map(|i| i.path.as_str());
        if let Some(req) = self.translate.take_pending_for_hardware(
            current_path,
            self.auto.file_gen,
            self.cast_active(),
            self.shutting_down,
        ) {
            self.translate_begin(
                req.target,
                req.source,
                req.silent,
                req.announce,
                req.force_calibration,
            );
        }
        self.auto_check();
    }

    pub(crate) fn on_translate_event(&mut self, event: TranslateEvent) {
        match event {
            TranslateEvent::Source {
                session, source, ..
            } if self.translate_run_is(session) => {
                let pending = self
                    .translate
                    .pending_source
                    .take()
                    .filter(|c| c.session == session);
                match (source, pending) {
                    (Ok((source, tag)), Some(config)) => self.translate_spawn(TranslationConfig {
                        source: Source::Track(source),
                        source_tag: tag,
                        ..config
                    }),
                    (Err(why), _) => {
                        log::warn!("translate: {why}");
                        self.translate.run = None;
                        self.auto_finished(session, TOutcome::Failed(TFail::Source), false);
                        self.osd(crate::controls::osd::Osd::error(
                            Key::TranslationErrorSource,
                        ));
                    }
                    _ => {}
                }
            }
            TranslateEvent::Phase { session, phase } if self.translate_run_is(session) => {
                if let Some(run) = self.translate.run.as_mut() {
                    if phase == TPhase::Preparing || phase == TPhase::Downloading {
                        run.percent = 0;
                    }
                    let downloaded =
                        run.phase == TPhase::Downloading && phase != TPhase::Downloading;
                    run.phase = phase;
                    if downloaded {
                        self.auto_downloaded();
                        self.refresh_settings_rows();
                    }
                }
                self.auto_phase(session, phase);
            }
            TranslateEvent::Progress { session, percent } if self.translate_run_is(session) => {
                let phase = self.translate.run.as_mut().map(|run| {
                    run.percent = percent;
                    run.phase
                });
                if phase == Some(TPhase::Downloading) {
                    self.osd(crate::controls::osd::Osd::TranslateDownload(percent));
                }
            }
            TranslateEvent::Track { session, srt } if self.translate_run_is(session) => {
                let select = self.auto.track_produced(session, self.loading);
                self.translate_show_track(srt, select);
            }
            TranslateEvent::Finished { session, outcome } if self.translate_run_is(session) => {
                let automatic = self.auto_session(session);
                let run = self.translate.run.take();
                let run_setup = run.as_ref().is_some_and(|r| r.setup_only);
                let was_calibrating = run.as_ref().is_some_and(|r| r.calibrating);
                let setup_only = self.auto_finished(session, outcome, false) || run_setup;
                let generated = run.and_then(|r| {
                    r.generated.map(|key| Follow {
                        path: r.path,
                        key,
                        automatic,
                    })
                });
                if run_setup || was_calibrating {
                    self.refresh_settings_rows();
                }
                match outcome {
                    TOutcome::Complete if setup_only => self.auto_check(),
                    TOutcome::Complete => self.osd(Key::OsdTranslateDone),
                    // Caught up with generated text that is not growing: starts again when it does.
                    TOutcome::UpTo => self.translate.follow = generated,
                    TOutcome::Failed(fail) => {
                        let message = failure_message(fail);
                        self.osd(crate::controls::osd::Osd::error(
                            crate::controls::osd::Osd::Message(message),
                        ));
                    }
                    TOutcome::Cancelled
                    | TOutcome::Declined
                    | TOutcome::NotReady
                    | TOutcome::TooSlow => {}
                }
            }
            // A late answer for a file that is not the loaded one any more.
            TranslateEvent::TrackAdded { file, .. } if file != crate::speech::file_session() => {}
            TranslateEvent::TrackAdded { path, id, .. } => {
                let again = match self.translate.track.as_mut().filter(|t| t.path == path) {
                    Some(track) => {
                        track.adding = false;
                        track.id = id;
                        let added = track.in_flight.take();
                        if id.is_some() {
                            track.loaded = added;
                        }
                        std::mem::take(&mut track.reload) && id.is_some()
                    }
                    None => false,
                };
                self.auto_track_added(id);
                if let (true, Some(track)) = (again, self.translate.track.as_ref()) {
                    let srt = track.srt.clone();
                    self.translate_show_track(srt, false);
                }
                self.auto_check();
            }
            TranslateEvent::Hardware {
                hardware,
                definitive,
            } => self.on_hardware(hardware, definitive),
            TranslateEvent::Readiness {
                request,
                model: Some(model),
                missing,
            } => self.auto_readiness(request, model, missing),
            TranslateEvent::Calibrating { session } if self.translate_run_is(session) => {
                if let Some(run) = self.translate.run.as_mut() {
                    run.calibrating = true;
                }
                self.refresh_settings_rows();
            }
            TranslateEvent::Calibrated {
                session,
                check,
                persist,
            } => {
                if self.translate_run_is(session)
                    && let Some(run) = self.translate.run.as_mut()
                {
                    run.calibrating = false;
                }
                let session_only = &mut self.auto.session_check;
                if accept_calibration(
                    self.translate.run.as_ref().map(|r| r.session),
                    session,
                    check,
                    persist,
                    &mut self.settings.translation_cpu_check,
                    session_only,
                ) {
                    self.commit_settings(true);
                } else {
                    self.refresh_settings_rows();
                }
            }
            TranslateEvent::ModelsChanged => {
                self.auto_downloaded();
                self.refresh_settings_rows();
            }
            TranslateEvent::Covered { session, ranges } => self.auto_covered(session, ranges),
            TranslateEvent::LookupAbandoned { request } => self.auto_lookup_abandoned(request),
            TranslateEvent::Cached {
                request,
                path,
                target,
                srt,
                complete,
            } => self.auto_cached(request, path, target, srt, complete),
            TranslateEvent::AutoAnswer {
                path,
                yes,
                never,
                withdrawn,
            } => self.auto_answer(path, yes, never, withdrawn),
            // Events of a run that is over.
            _ => {}
        }
    }

    pub(crate) fn translation_shutdown(&mut self) {
        self.auto.question_withdrawn(false);
        self.auto_option_turned_off();
        self.translate_cancel(false);
    }
}

#[cfg(test)]
mod tests;
