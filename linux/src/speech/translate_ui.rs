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

use super::speech_ui::swap_track;
use crate::app::state::Inner;
use crate::dialogs::confirm;
use crate::dialogs::confirm::Buttons;
use crate::i18n;
use crate::i18n::Key;
use crate::menus::{TranslateMenu, TranslateRun};
use crate::speech::auto::FollowAction;
use crate::speech::logic::{self, TranslateAvail};
use crate::speech::models;
use crate::speech::translate::{self, Config, Source};
use crate::speech::worker::Handle;
use crate::speech::{
    self, AskKind, Question, SpeechEvent, TFail, TOutcome, TPhase, TranslateEvent,
};
use crate::theme;

mod start;
mod state;

/// What a translation reads its lines from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SubtitleSource {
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

pub(crate) struct TranslateUi {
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
pub(crate) struct Launch {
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
    pub(crate) fn new() -> TranslateUi {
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
    let name = i18n::language_name(target).map_or_else(|| target.to_uppercase(), str::to_string);
    i18n::text_with(Key::TranslationTrackTitle, &[("language", &name)])
}

/// The reason a request to the translation server failed, in the user's language.
fn failure_text(fail: logic::TranslateFail) -> String {
    use logic::TranslateFail as F;
    let key = match fail {
        F::Network => Key::TranslationReasonNetwork,
        F::Timeout => Key::TranslationReasonTimeout,
        F::Server(code) => {
            return i18n::text_with(Key::TranslationReasonServer, &[("code", &code.to_string())]);
        }
        F::Other => Key::TranslationReasonOther,
    };
    i18n::text(key).to_string()
}

/// The message for a failed translation.
fn failure_message(fail: TFail) -> String {
    let reason = |key: Key| i18n::text(key).to_string();
    match fail {
        TFail::Service(f) => {
            i18n::text_with(Key::TranslationFailed, &[("reason", &failure_text(f))])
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
            i18n::language().code(),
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

    pub(crate) fn translate_menu_state(&self) -> TranslateMenu {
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
            i18n::language_name(&target).map_or_else(|| target.to_uppercase(), str::to_string);
        TranslateMenu {
            run,
            language,
            avail,
        }
    }

    pub(crate) fn translate_toggle(self: &Rc<Self>) {
        if self.translate.borrow().run.is_some() {
            self.translate_cancel(true);
        } else {
            self.translate_start();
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
                        self.osd_error(|| i18n::text(Key::TranslationErrorSource).to_string());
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
                            i18n::text_with(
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
                        || i18n::text(Key::OsdTranslateDone).to_string(),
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
    pub(crate) fn translate_shutdown(self: &Rc<Self>) {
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
mod tests;
