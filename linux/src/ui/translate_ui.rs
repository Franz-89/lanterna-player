//! Translating subtitles on the window side: the menu entry, the run (its thread lives in
//! `speech/translate.rs`) and the translated track in the player. Like the generation, everything here is quick; the work runs on its own threads and
//! only sends events.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use lanterna_core::speech::lang;
use lanterna_core::speech::source::{TrackSource, track_source};
use lanterna_core::{MediaInfo, Player, Track, TrackKind};

use super::Inner;
use super::confirm::{self, Buttons};
use super::speech_ui::swap_track;
use crate::menu::{TranslateMenu, TranslateRun};
use crate::speech::auto::FollowAction;
use crate::speech::logic::{self, TranslateAvail};
use crate::speech::models;
use crate::speech::translate::{self, Config, Source};
use crate::speech::worker::Handle;
use crate::speech::{
    self, AskKind, Question, SpeechEvent, TFail, TOutcome, TPhase, TranslateEvent,
};
use crate::strings::{self, Key};
use crate::theme;

/// What a translation reads its lines from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SubtitleSource {
    /// A subtitle track of the player (embedded or external), by its id.
    Track(i64),
    /// The generated subtitles of this cache entry.
    Generated(String),
    /// No subtitles: the run only gets the engine and the model ready.
    Setup,
}

/// A translation in progress.
struct Run {
    session: u64,
    path: String,
    phase: TPhase,
    percent: u8,
    handle: Handle,
    /// The cache entry of the generated text this run follows, if it follows one.
    generated: Option<String>,
    /// The run only gets the engine and the model ready.
    setup_only: bool,
    /// The processor is being checked (the settings row says so).
    calibrating: bool,
}

/// The translated subtitle track of the loaded file.
struct TrackState {
    path: String,
    /// The SRT the track should show.
    srt: PathBuf,
    /// The SRT added to the player last, and the one being added now.
    loaded: Option<PathBuf>,
    in_flight: Option<PathBuf>,
    id: Option<i64>,
    adding: bool,
    reload: bool,
}

/// A translation that caught up with generated text that is not being generated now: it starts again
/// by itself when that entry grows.
#[derive(Clone)]
struct Follow {
    path: String,
    /// The cache entry of the generated text.
    key: String,
    /// The run was an automatic one: it goes on only while the option is on.
    automatic: bool,
}

pub(super) struct TranslateUi {
    run: Option<Run>,
    next_session: u64,
    position: Arc<AtomicU64>,
    track: Option<TrackState>,
    /// The target of the translated track, for its title.
    pub(super) target: Option<String>,
    /// The service dialog is open.
    /// The configuration that waits for the player to say which stream the subtitle is.
    pending: Option<Config>,
    follow: Option<Follow>,
    /// A start that waits for the hardware to be read (a translation needs to know the card).
    after_hardware: Option<LaunchRequest>,
}

/// Everything a start needs, kept while the hardware is being read.
#[derive(Clone)]
struct LaunchRequest {
    target: String,
    source: SubtitleSource,
    how: Launch,
    /// The file load the start was asked for.
    file: u64,
}

/// How a start differs from the plain one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Launch {
    /// Show the starting message (the automatic translation has its own indicator).
    pub announce: bool,
    /// A background resumption: it never asks or tells.
    pub silent: bool,
    /// Measure the processor again even if a verdict was saved.
    pub force_calibration: bool,
}

impl Launch {
    pub(super) fn plain(announce: bool) -> Launch {
        Launch {
            announce,
            silent: false,
            force_calibration: false,
        }
    }
}

impl TranslateUi {
    pub(super) fn new() -> TranslateUi {
        TranslateUi {
            run: None,
            next_session: 1,
            position: Arc::new(AtomicU64::new(0f64.to_bits())),
            track: None,
            target: None,
            pending: None,
            follow: None,
            after_hardware: None,
        }
    }

    /// A start that waited for the hardware, if the file it was asked for is still the loaded one.
    pub(super) fn take_after_hardware(&mut self) -> Option<(String, SubtitleSource, Launch)> {
        let request = self.after_hardware.take()?;
        (request.file == speech::file_session()).then_some((
            request.target,
            request.source,
            request.how,
        ))
    }

    pub(super) fn set_calibrating(&mut self, on: bool) {
        if let Some(run) = self.run.as_mut() {
            run.calibrating = on;
        }
    }

    /// The processor is being checked.
    pub(super) fn calibrating(&self) -> bool {
        self.run.as_ref().is_some_and(|r| r.calibrating)
    }

    /// A translation is using the model (see [`logic::models_busy`]).
    pub(super) fn phase(&self) -> Option<TPhase> {
        self.run.as_ref().map(|r| r.phase)
    }
}

/// The track title: `Italian (translated)`.
pub(super) fn track_title(target: &str) -> String {
    let name = strings::language_name(target).map_or_else(|| target.to_uppercase(), str::to_string);
    strings::text_with(Key::TranslationTrackTitle, &[("language", &name)])
}

/// The reason a request to the translation server failed, in the user's language.
fn failure_text(fail: logic::TranslateFail) -> String {
    use logic::TranslateFail as F;
    let key = match fail {
        F::Network => Key::TranslationReasonNetwork,
        F::Timeout => Key::TranslationReasonTimeout,
        F::Server(code) => {
            return strings::text_with(
                Key::TranslationReasonServer,
                &[("code", &code.to_string())],
            );
        }
        F::Other => Key::TranslationReasonOther,
    };
    strings::text(key).to_string()
}

/// The message for a failed translation.
fn failure_message(fail: TFail) -> String {
    let reason = |key: Key| strings::text(key).to_string();
    match fail {
        TFail::Service(f) => {
            strings::text_with(Key::TranslationFailed, &[("reason", &failure_text(f))])
        }
        TFail::Download(_) => reason(Key::SpeechErrorNetwork),
        TFail::Engine => reason(Key::TranslationErrorEngine),
        TFail::Source => reason(Key::TranslationErrorSource),
        TFail::MissingFfmpeg => reason(Key::SpeechErrorFfmpeg),
        TFail::Unknown => reason(Key::TranslationErrorUnknown),
    }
}

fn buttons_for(kind: AskKind) -> Buttons {
    match kind {
        AskKind::Download => Buttons::Download,
        AskKind::Ok => Buttons::OkCancel,
        AskKind::DeleteKeep => Buttons::DeleteKeep,
    }
}

/// Shows a question of a thread of the feature: the confirmation of a download carries a link.
pub(super) fn show_question(parent: &impl gtk::prelude::IsA<gtk::Widget>, question: Question) {
    let buttons = buttons_for(question.kind);
    let text = question.text.clone();
    let link = question.link.clone();
    let answer = move |yes| question.answer(yes);
    match link {
        Some(link) => confirm::ask_linked(parent, &text, &link, buttons, answer),
        None => confirm::ask(parent, &text, buttons, answer),
    }
}

impl Inner {
    /// The language subtitles are translated into: the preferred subtitle language, else the interface's.
    pub(super) fn translation_target(&self) -> String {
        logic::translation_target(
            &self.controller.settings().subtitle_languages,
            strings::language().code(),
        )
    }

    pub(super) fn selected_subtitle(&self) -> Option<Track> {
        let id = self.controller.state().subtitle_track?;
        self.controller
            .tracks()
            .into_iter()
            .find(|t| t.kind == TrackKind::Subtitle && t.id == id)
    }

    pub(super) fn selected_is_generated(&self) -> bool {
        self.speech_track_id().is_some()
            && self.speech_track_id() == self.controller.state().subtitle_track
    }

    fn selected_is_translated(&self) -> bool {
        let selected = self.controller.state().subtitle_track;
        self.translate
            .borrow()
            .track
            .as_ref()
            .is_some_and(|t| t.id.is_some() && t.id == selected)
    }

    fn translate_avail(&self, target: &str) -> TranslateAvail {
        let spoken = if self.selected_is_translated() {
            self.translate.borrow().target.clone()
        } else if self.selected_is_generated() {
            self.speech_language()
        } else {
            self.selected_subtitle().and_then(|t| t.lang)
        };
        logic::translate_avail(self.selected_subtitle().as_ref(), spoken.as_deref(), target)
    }

    pub(super) fn translate_menu_state(&self) -> TranslateMenu {
        let target = self.translation_target();
        let run = match self.translate.borrow().run.as_ref() {
            None => TranslateRun::Idle,
            Some(r) if r.phase == TPhase::Downloading => TranslateRun::Downloading(r.percent),
            Some(r) => TranslateRun::Translating(r.percent),
        };
        let has_media = self.s.borrow().wanted && self.controller.media().is_some();
        let avail = if self.cast_active() || !has_media {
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

    pub(super) fn translate_toggle(self: &Rc<Self>) {
        if self.translate.borrow().run.is_some() {
            self.translate_cancel(true);
        } else {
            self.translate_start();
        }
    }

    fn translate_start(self: &Rc<Self>) {
        if self.cast_active() || self.translate.borrow().run.is_some() {
            return;
        }
        let target = self.translation_target();
        if self.translate_avail(&target) != TranslateAvail::Ready {
            return;
        }
        // The generated track is followed as it grows; any other is read once. The tag that tells the
        // translations of a file apart is the cache key of the generated entry itself, so that another
        // spoken language or audio track makes another translation.
        let Some(source) = self.subtitle_source() else {
            return;
        };
        self.auto_manual_start();
        self.translate_launch(target, source, Launch::plain(true));
    }

    /// The subtitles shown, as a translation reads them: the generated ones by their cache entry,
    /// any other track by its id.
    pub(super) fn subtitle_source(&self) -> Option<SubtitleSource> {
        if self.selected_is_generated() {
            self.speech_track_key().map(SubtitleSource::Generated)
        } else {
            self.controller
                .state()
                .subtitle_track
                .map(SubtitleSource::Track)
        }
    }

    /// The translated track is in the player, or on its way there.
    pub(super) fn translation_present(&self) -> bool {
        self.translate
            .borrow()
            .track
            .as_ref()
            .is_some_and(|t| t.adding || t.id.is_some())
    }

    pub(super) fn translated_id(&self) -> Option<i64> {
        self.translate.borrow().track.as_ref()?.id
    }

    pub(super) fn translate_take_after_hardware(&self) -> Option<(String, SubtitleSource, Launch)> {
        self.translate.borrow_mut().take_after_hardware()
    }

    pub(super) fn translate_session(&self) -> Option<u64> {
        self.translate.borrow().run.as_ref().map(|r| r.session)
    }

    /// Starts again on the generated text of `follow`, after the generation made more of it.
    fn translate_follow(self: &Rc<Self>, follow: Follow) {
        let current = self
            .controller
            .media()
            .is_some_and(|i| i.path == follow.path);
        if self.cast_active() || self.translate.borrow().run.is_some() || !current {
            return;
        }
        let target = self
            .translate
            .borrow()
            .target
            .clone()
            .unwrap_or_else(|| self.translation_target());
        if follow.automatic {
            match self.auto_follow() {
                FollowAction::Retry => self.translate.borrow_mut().follow = Some(follow),
                FollowAction::Start => {
                    self.auto_start(target, SubtitleSource::Generated(follow.key))
                }
                FollowAction::Drop => {}
            }
        } else {
            self.auto_manual_start();
            self.translate_launch(
                target,
                SubtitleSource::Generated(follow.key),
                Launch::plain(true),
            );
        }
    }

    /// The generation added text: a translation that had caught up with it goes on.
    pub(super) fn translate_generation_grew(self: &Rc<Self>) {
        let Some(follow) = self.translate.borrow().follow.clone() else {
            return;
        };
        if self.translate.borrow().run.is_none()
            && self.speech_track_key().as_deref() == Some(follow.key.as_str())
        {
            self.translate.borrow_mut().follow = None;
            self.translate_follow(follow);
        }
    }

    /// Starts a translation. `announce` shows the starting message; the automatic translation has
    /// its own indicator instead.
    pub(super) fn translate_launch(
        self: &Rc<Self>,
        target: String,
        source: SubtitleSource,
        how: Launch,
    ) {
        if self.speech_deleting_notice() {
            return;
        }
        let announce = how.announce;
        let setup_only = source == SubtitleSource::Setup;
        // The card decides the model: until it has been read the start waits for it.
        let Some(hardware) = models::effective_hardware() else {
            self.translate.borrow_mut().after_hardware = Some(LaunchRequest {
                target,
                source,
                how,
                file: speech::file_session(),
            });
            self.hardware_wanted();
            return;
        };
        let (path, duration) = match self.controller.media() {
            Some(info) => (info.path, info.duration),
            None if setup_only => (String::new(), 0.0),
            None => return,
        };
        let ffmpeg = crate::cast::find_ffmpeg().unwrap_or_default();
        let Some(target_name) = lang::english_name(&target) else {
            return;
        };
        let handle = Handle::new();
        let (session, config) = {
            let mut translate = self.translate.borrow_mut();
            let session = translate.next_session;
            translate.next_session += 1;
            translate
                .position
                .store(self.controller.state().position.to_bits(), Ordering::SeqCst);
            let speech = self.speech.borrow();
            let settings = self.controller.settings();
            let config = Config {
                session,
                events: Arc::clone(&speech.events),
                media: PathBuf::from(&path),
                duration,
                ffmpeg,
                dirs: speech.dirs.clone(),
                #[cfg(test)]
                test_server: None,
                source: Source::Generated { key: String::new() },
                source_tag: String::new(),
                target: target.clone(),
                target_name: target_name.to_string(),
                position: Arc::clone(&translate.position),
                stop: Arc::clone(&handle.stop),
                slot: Arc::clone(&handle.slot),
                feed: Arc::clone(&speech.feed),
                setup_only,
                silent: how.silent,
                choice: settings.translation_choice,
                hardware,
                cpu_check: self.translation_check(&settings),
                force_calibration: how.force_calibration,
            };
            (session, config)
        };
        {
            let mut translate = self.translate.borrow_mut();
            if !setup_only {
                translate.target = Some(target);
                translate.follow = None;
            }
            translate.run = Some(Run {
                session,
                path,
                phase: TPhase::Preparing,
                percent: 0,
                handle,
                generated: match &source {
                    SubtitleSource::Generated(key) => Some(key.clone()),
                    _ => None,
                },
                setup_only,
                calibrating: false,
            });
        }
        if announce && !setup_only {
            self.osd(
                || strings::text(Key::OsdTranslateStarting).to_string(),
                theme::OSD_HOLD,
            );
        }
        self.refresh_menu_if_closed();
        match source {
            SubtitleSource::Generated(key) => self.translate_spawn(Config {
                source: Source::Generated { key: key.clone() },
                source_tag: key,
                ..config
            }),
            SubtitleSource::Track(id) => self.translate_resolve_source(config, id),
            SubtitleSource::Setup => self.translate_spawn(config),
        }
    }

    /// An external or embedded track: ask the player which stream it is, then start. The question
    /// runs on the player's command queue, behind any file load already queued, and the answer is
    /// only used if the same file is still loaded.
    fn translate_resolve_source(self: &Rc<Self>, config: Config, id: i64) {
        let session = config.session;
        let path = config.media.to_string_lossy().into_owned();
        let file_session = speech::file_session();
        // The config waits on the window thread for the answer of the player's queue.
        self.translate.borrow_mut().pending = Some(config);
        let events = Arc::clone(&self.speech.borrow().events);
        self.controller
            .on_player("translation source", move |player| {
                let found = if speech::file_session() != file_session
                    || player.mpv_property("path").ok().as_deref() != Some(path.as_str())
                {
                    Err("the file changed".to_string())
                } else {
                    resolve_track_source(player, id)
                };
                events.push(SpeechEvent::Translate(TranslateEvent::Source {
                    session,
                    file: file_session,
                    source: found,
                }));
            });
    }

    fn translate_spawn(self: &Rc<Self>, config: Config) {
        if let Err(e) = translate::spawn(config) {
            log::warn!("translate: cannot start the thread: {e}");
            let session = self.translate.borrow_mut().run.take().map(|r| r.session);
            if let Some(session) = session {
                self.auto_finished(session, TOutcome::Failed(TFail::Unknown), false);
            }
            self.osd_error(|| strings::text(Key::TranslationErrorUnknown).to_string());
            self.refresh_menu_if_closed();
        }
    }

    /// Ends the translation. `notice` shows that it was stopped.
    pub(super) fn translate_cancel(self: &Rc<Self>, notice: bool) {
        let run = {
            let mut translate = self.translate.borrow_mut();
            translate.pending = None;
            translate.follow = None;
            translate.run.take()
        };
        let Some(run) = run else {
            return;
        };
        run.handle.cancel();
        if run.calibrating {
            self.refresh_settings_rows();
        }
        if notice && self.controller.media().is_some_and(|i| i.path == run.path) {
            self.auto_user_choice(true);
        }
        self.auto_finished(run.session, TOutcome::Cancelled, notice);
        if notice {
            let key = if run.phase == TPhase::Downloading {
                Key::OsdSpeechDownloadCancelled
            } else {
                Key::OsdTranslateStopped
            };
            self.osd(move || strings::text(key).to_string(), theme::OSD_HOLD);
        }
        self.refresh_menu_if_closed();
    }

    /// A file is being opened: the swap on its way is forgotten (its answer would be discarded).
    pub(super) fn translate_forget_swap(&self) {
        if let Some(track) = self.translate.borrow_mut().track.as_mut() {
            track.adding = false;
            track.reload = false;
            track.in_flight = None;
        }
    }

    /// Ends the run for a file that is being opened or loaded; a translation waiting for the
    /// generated text to grow stays (it only goes on for the same file).
    pub(super) fn translate_cancel_keeping_follow(self: &Rc<Self>) {
        let follow = self.translate.borrow_mut().follow.take();
        self.translate_cancel(false);
        self.translate.borrow_mut().follow = follow;
    }

    /// A file was loaded: a translation belongs to the file it started on.
    pub(super) fn translate_loaded(self: &Rc<Self>, info: &MediaInfo) {
        // A run belongs to the load it started on, a reload of the same path included.
        self.translate_cancel_keeping_follow();
        let mut translate = self.translate.borrow_mut();
        // A file that was just loaded has none of the tracks added to the one before.
        if translate
            .track
            .as_ref()
            .is_some_and(|t| t.path != info.path)
        {
            translate.target = None;
        }
        translate.track = None;
        if translate
            .follow
            .as_ref()
            .is_some_and(|f| f.automatic || f.path != info.path)
        {
            translate.follow = None;
        }
    }

    /// The playback state changed: the translation follows the position.
    pub(super) fn translate_state(&self) {
        let translate = self.translate.borrow();
        if translate.run.is_some() {
            translate
                .position
                .store(self.controller.state().position.to_bits(), Ordering::SeqCst);
        }
    }

    /// Adds the translated subtitles as a track, or replaces it after it grew (as the generated track does).
    pub(super) fn translate_show_track(self: &Rc<Self>, srt: PathBuf, select: bool) {
        let Some(info) = self.controller.media() else {
            return;
        };
        if self.controller.player().is_none() {
            return;
        }
        let path = info.path;
        let mut remove: Vec<String> = Vec::new();
        let (title, events, select, takeover) = {
            let mut translate = self.translate.borrow_mut();
            // Only the first time the track goes into the player is it selected for the viewer; when it
            // grows later, the choice made meanwhile (another track, or none) stays.
            let select = select
                && !translate
                    .track
                    .as_ref()
                    .is_some_and(|t| t.path == path && t.loaded.is_some());
            if let Some(track) = translate.track.as_mut().filter(|t| t.path == path) {
                track.srt = srt.clone();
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
                translate.track = Some(TrackState {
                    path: path.clone(),
                    srt: srt.clone(),
                    loaded: None,
                    in_flight: Some(srt.clone()),
                    id: None,
                    adding: true,
                    reload: false,
                });
            }
            let title = track_title(translate.target.as_deref().unwrap_or(""));
            // A choice made by hand meanwhile wins over the selection of an automatic run.
            let takeover = (select
                && translate
                    .run
                    .as_ref()
                    .is_none_or(|r| self.auto_session(r.session)))
            .then(|| self.auto_took_over());
            (
                title,
                Arc::clone(&self.speech.borrow().events),
                select,
                takeover,
            )
        };
        let file_session = speech::file_session();
        // On the player's command queue, after any file load queued before it, so a swap never
        // interleaves with an open or another track command.
        self.controller
            .on_player("translated subtitles", move |player| {
                if speech::file_session() != file_session {
                    return;
                }
                let file = srt.to_string_lossy().into_owned();
                remove.push(file.clone());
                let select = select && !takeover.is_some_and(|flag| flag.load(Ordering::SeqCst));
                let added = swap_track(player, &remove, &file, &title, select);
                let id = added.as_ref().ok().copied().flatten();
                if let Err(e) = &added {
                    log::warn!("translate: cannot add the translated subtitles: {e}");
                }
                events.push(SpeechEvent::Translate(TranslateEvent::TrackAdded {
                    path,
                    file: file_session,
                    id,
                }));
            });
    }

    pub(super) fn translate_run_is(&self, session: u64) -> bool {
        self.translate
            .borrow()
            .run
            .as_ref()
            .is_some_and(|r| r.session == session)
    }

    /// A question of a translation: shown while its run is the current one, else answered "no".
    pub(super) fn translate_ask(self: &Rc<Self>, session: u64, question: Question) {
        if self.translate_run_is(session) {
            show_question(&self.window, question);
        } else {
            question.answer(false);
        }
    }

    pub(super) fn on_translate_event(self: &Rc<Self>, event: TranslateEvent) {
        match event {
            TranslateEvent::Source {
                session,
                file,
                source,
            } if self.translate_run_is(session) => {
                if file != speech::file_session() {
                    // The file changed meanwhile: this run belongs to the one before.
                    self.translate_cancel(false);
                    return;
                }
                let pending = {
                    let mut translate = self.translate.borrow_mut();
                    translate.pending.take().filter(|c| c.session == session)
                };
                match (source, pending) {
                    (Ok((source, tag)), Some(config)) => self.translate_spawn(Config {
                        source: Source::Track(source),
                        source_tag: tag,
                        ..config
                    }),
                    (Err(why), _) => {
                        log::warn!("translate: {why}");
                        self.translate.borrow_mut().run = None;
                        self.auto_finished(session, TOutcome::Failed(TFail::Source), false);
                        self.osd_error(|| strings::text(Key::TranslationErrorSource).to_string());
                        self.refresh_menu_if_closed();
                    }
                    _ => {}
                }
            }
            TranslateEvent::Phase { session, phase } if self.translate_run_is(session) => {
                let mut downloaded = false;
                if let Some(run) = self.translate.borrow_mut().run.as_mut() {
                    if phase == TPhase::Preparing || phase == TPhase::Downloading {
                        run.percent = 0;
                    }
                    downloaded = run.phase == TPhase::Downloading && phase != TPhase::Downloading;
                    run.phase = phase;
                }
                if downloaded {
                    self.auto_refresh_engine();
                }
                self.auto_phase(session, phase);
                self.refresh_menu_if_closed();
            }
            TranslateEvent::Progress { session, percent } if self.translate_run_is(session) => {
                let phase = self.translate.borrow_mut().run.as_mut().map(|run| {
                    run.percent = percent;
                    run.phase
                });
                if phase == Some(TPhase::Downloading) {
                    self.osd(
                        move || {
                            strings::text_with(
                                Key::OsdTranslateDownloading,
                                &[("percent", &percent.to_string())],
                            )
                        },
                        theme::OSD_HOLD,
                    );
                }
                self.refresh_menu_if_closed();
            }
            TranslateEvent::Track { session, srt } if self.translate_run_is(session) => {
                let select = self.auto_track_produced(session);
                self.translate_show_track(srt, select)
            }
            TranslateEvent::Finished { session, outcome } if self.translate_run_is(session) => {
                let automatic = self.auto_session(session);
                let run = self.translate.borrow_mut().run.take();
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
                    TOutcome::Complete => self.osd(
                        || strings::text(Key::OsdTranslateDone).to_string(),
                        theme::OSD_HOLD,
                    ),
                    // Caught up with generated text that is not growing: starts again when it does.
                    TOutcome::UpTo => self.translate.borrow_mut().follow = generated,
                    TOutcome::Failed(fail) => self.osd_error(move || failure_message(fail)),
                    TOutcome::Cancelled
                    | TOutcome::Declined
                    | TOutcome::NotReady
                    | TOutcome::TooSlow => {}
                }
                self.refresh_menu_if_closed();
            }
            // A late answer for a file that is not the loaded one any more.
            TranslateEvent::TrackAdded { file, .. } if file != speech::file_session() => {}
            TranslateEvent::TrackAdded { path, id, .. } => {
                let again = {
                    let mut translate = self.translate.borrow_mut();
                    match translate.track.as_mut().filter(|t| t.path == path) {
                        Some(track) => {
                            track.adding = false;
                            track.id = id;
                            let added = track.in_flight.take();
                            if id.is_some() {
                                track.loaded = added;
                            }
                            (std::mem::take(&mut track.reload) && id.is_some())
                                .then(|| track.srt.clone())
                        }
                        None => None,
                    }
                };
                self.auto_track_added(id);
                if let Some(srt) = again {
                    self.translate_show_track(srt, false);
                }
                self.auto_check();
                self.refresh_menu_if_closed();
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
            TranslateEvent::Local { request, local } => self.auto_local(request, local),
            TranslateEvent::Hardware => self.on_hardware(),
            TranslateEvent::CredentialsCleaned => {
                let mut settings = self.controller.settings();
                if !settings.credentials_cleaned {
                    settings.credentials_cleaned = true;
                    self.controller.update_settings(settings);
                }
            }
            TranslateEvent::Calibrating { session } if self.translate_run_is(session) => {
                self.translate.borrow_mut().set_calibrating(true);
                self.refresh_settings_rows();
            }
            TranslateEvent::Calibrated {
                session,
                check,
                persist,
            } => self.on_calibrated(session, check, persist),
            TranslateEvent::ModelsChanged => {
                self.auto_refresh_engine();
                self.refresh_settings_rows();
                self.auto_check();
            }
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

    /// The window is closing: nothing may keep running.
    pub(super) fn translate_shutdown(self: &Rc<Self>) {
        self.auto_shutdown();
        self.translate_cancel(false);
    }
}

/// The stream and cache tag of the subtitle track `id` of the loaded file.
pub(super) fn resolve_track_source(
    player: &Player,
    id: i64,
) -> Result<(TrackSource, String), String> {
    let media = player.cast_media().map_err(|e| e.to_string())?;
    let stream = media
        .subtitles
        .iter()
        .find(|s| s.id == id)
        .ok_or("the subtitle track is gone")?;
    let source = track_source(stream)?;
    let tag = match &source {
        TrackSource::Embedded { ff_index } => format!("e{ff_index}"),
        TrackSource::Srt(path) | TrackSource::Convert(path) => translate::file_tag(path),
    };
    Ok((source, tag))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::Lang;

    #[test]
    fn the_track_title_names_the_target_language() {
        strings::set_language(Lang::En);
        assert_eq!(track_title("it"), "Italian (translated)");
        assert_eq!(track_title("xx"), "XX (translated)");
    }

    #[test]
    fn the_failure_messages_name_the_reason() {
        strings::set_language(Lang::En);
        let server = failure_message(TFail::Service(logic::TranslateFail::Server(401)));
        assert!(server.contains("401"), "{server}");
        assert_ne!(
            failure_message(TFail::Engine),
            failure_message(TFail::Source)
        );
        for lang in Lang::ALL {
            strings::set_language(*lang);
            for fail in [
                TFail::Engine,
                TFail::Source,
                TFail::MissingFfmpeg,
                TFail::Unknown,
                TFail::Download(speech::Fail::Network),
            ] {
                assert!(!failure_message(fail).is_empty(), "{lang:?} {fail:?}");
            }
        }
    }

    #[test]
    fn each_kind_of_question_has_its_own_buttons() {
        assert_eq!(buttons_for(AskKind::Download), Buttons::Download);
        assert_eq!(buttons_for(AskKind::Ok), Buttons::OkCancel);
    }
}
