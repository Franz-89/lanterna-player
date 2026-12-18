//! Translating subtitles on the window side: the menu entry, the run (its thread lives in
//! `speech/translate.rs`), the translated track in the player and the dialog of the online
//! service. Like the generation, everything here is quick; the work runs on its own threads and
//! only sends events.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gtk::{gio, glib};
use lanterna_core::speech::source::{TrackSource, track_source};
use lanterna_core::speech::{TranslationEngine, lang, service};
use lanterna_core::{MediaInfo, Player, Track, TrackKind};

use super::confirm::{self, Buttons};
use super::speech_ui::swap_track;
use super::translation_dialog;
use super::{Inner, alive};
use crate::menu::{TranslateMenu, TranslateRun};
use crate::speech::form::{self, Form};
use crate::speech::logic::{self, TranslateAvail};
use crate::speech::translate::{self, Config, Source};
use crate::speech::worker::Handle;
use crate::speech::{
    self, AskKind, Question, SpeechEvent, TFail, TOutcome, TPhase, TranslateEvent, keyring,
};
use crate::strings::{self, Key};
use crate::theme;

/// A translation in progress.
struct Run {
    session: u64,
    path: String,
    phase: TPhase,
    percent: u8,
    handle: Handle,
    /// The cache entry of the generated text this run follows, if it follows one.
    generated: Option<String>,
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
}

pub(super) struct TranslateUi {
    run: Option<Run>,
    next_session: u64,
    position: Arc<AtomicU64>,
    track: Option<TrackState>,
    /// The target of the translated track, for its title.
    target: Option<String>,
    /// The service dialog is open.
    setting_up: bool,
    /// The configuration that waits for the player to say which stream the subtitle is.
    pending: Option<Config>,
    follow: Option<Follow>,
}

impl TranslateUi {
    pub(super) fn new() -> TranslateUi {
        TranslateUi {
            run: None,
            next_session: 1,
            position: Arc::new(AtomicU64::new(0f64.to_bits())),
            track: None,
            target: None,
            setting_up: false,
            pending: None,
            follow: None,
        }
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

/// The message for a failed translation.
fn failure_message(fail: TFail) -> String {
    let reason = |key: Key| strings::text(key).to_string();
    match fail {
        TFail::Service(f) => strings::text_with(
            Key::TranslationFailed,
            &[("reason", &form::failure_text(f))],
        ),
        TFail::Download(_) => reason(Key::SpeechErrorNetwork),
        TFail::Engine => reason(Key::TranslationErrorEngine),
        TFail::Source => reason(Key::TranslationErrorSource),
        TFail::Setup => reason(Key::TranslationErrorSetup),
        TFail::MissingFfmpeg => reason(Key::SpeechErrorFfmpeg),
        TFail::Unknown => reason(Key::TranslationErrorUnknown),
    }
}

fn buttons_for(kind: AskKind) -> Buttons {
    match kind {
        AskKind::Download => Buttons::Download,
        AskKind::Continue => Buttons::Continue,
        AskKind::Ok => Buttons::OkCancel,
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
    fn translation_target(&self) -> String {
        logic::translation_target(
            &self.controller.settings().subtitle_languages,
            strings::language().code(),
        )
    }

    fn selected_subtitle(&self) -> Option<Track> {
        let id = self.controller.state().subtitle_track?;
        self.controller
            .tracks()
            .into_iter()
            .find(|t| t.kind == TrackKind::Subtitle && t.id == id)
    }

    fn selected_is_generated(&self) -> bool {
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
        let source = if self.selected_is_generated() {
            self.speech_track_key()
                .map(|key| (Source::Generated { key: key.clone() }, key))
        } else {
            None
        };
        self.translate_launch(target, source);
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
        self.translate_launch(
            target,
            Some((
                Source::Generated {
                    key: follow.key.clone(),
                },
                follow.key,
            )),
        );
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

    fn translate_launch(self: &Rc<Self>, target: String, source: Option<(Source, String)>) {
        if self.speech_deleting_notice() {
            return;
        }
        let settings = self.controller.settings();
        let engine = settings.translation_engine;
        let online = translation_dialog::configured_form(&settings);
        if engine == TranslationEngine::Online && online.is_none() {
            self.translation_setup();
            return;
        }
        let Some(info) = self.controller.media() else {
            return;
        };
        let ffmpeg = crate::cast::find_ffmpeg().unwrap_or_default();
        let Some(target_name) = lang::english_name(&target) else {
            return;
        };
        // The notice that the text goes online is asked once for each service and address.
        let ask_about = online
            .as_ref()
            .filter(|f| {
                !service::is_local_address(&f.address)
                    && !settings.translation_notice.contains(&form::notice_id(f))
            })
            .map(|f| form::service_name(&f.service));
        let handle = Handle::new();
        let (session, config) = {
            let mut translate = self.translate.borrow_mut();
            let session = translate.next_session;
            translate.next_session += 1;
            translate
                .position
                .store(self.controller.state().position.to_bits(), Ordering::SeqCst);
            let speech = self.speech.borrow();
            let config = Config {
                session,
                events: Arc::clone(&speech.events),
                media: PathBuf::from(&info.path),
                duration: info.duration,
                ffmpeg,
                dirs: speech.dirs.clone(),
                engine,
                online,
                key_from_keyring: true,
                ask_about,
                source: Source::Generated { key: String::new() },
                source_tag: String::new(),
                target: target.clone(),
                target_name: target_name.to_string(),
                position: Arc::clone(&translate.position),
                stop: Arc::clone(&handle.stop),
                slot: Arc::clone(&handle.slot),
                feed: Arc::clone(&speech.feed),
            };
            (session, config)
        };
        {
            let mut translate = self.translate.borrow_mut();
            translate.target = Some(target);
            translate.follow = None;
            translate.run = Some(Run {
                session,
                path: info.path,
                phase: TPhase::Preparing,
                percent: 0,
                handle,
                generated: source.as_ref().and_then(|(s, _)| match s {
                    Source::Generated { key } => Some(key.clone()),
                    Source::Track(_) => None,
                }),
            });
        }
        self.osd(
            || strings::text(Key::OsdTranslateStarting).to_string(),
            theme::OSD_HOLD,
        );
        self.refresh_menu_if_closed();
        match source {
            Some((source, tag)) => self.translate_spawn(Config {
                source,
                source_tag: tag,
                ..config
            }),
            None => self.translate_resolve_source(config),
        }
    }

    /// An external or embedded track: ask the player which stream it is, then start. The question
    /// runs on the player's command queue, behind any file load already queued, and the answer is
    /// only used if the same file is still loaded.
    fn translate_resolve_source(self: &Rc<Self>, config: Config) {
        let session = config.session;
        let Some(id) = self.controller.state().subtitle_track else {
            self.translate.borrow_mut().run = None;
            return;
        };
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
            self.translate.borrow_mut().run = None;
            self.osd(
                || strings::text(Key::TranslationErrorUnknown).to_string(),
                theme::OSD_HOLD_ERROR,
            );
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
            .is_some_and(|f| f.path != info.path)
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
    fn translate_show_track(self: &Rc<Self>, srt: PathBuf, select: bool) {
        let Some(info) = self.controller.media() else {
            return;
        };
        if self.controller.player().is_none() {
            return;
        }
        let path = info.path;
        let mut remove: Vec<String> = Vec::new();
        let (title, events, select) = {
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
            (title, Arc::clone(&self.speech.borrow().events), select)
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

    fn translate_run_is(&self, session: u64) -> bool {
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
                        self.osd(
                            || strings::text(Key::TranslationErrorSource).to_string(),
                            theme::OSD_HOLD_ERROR,
                        );
                        self.refresh_menu_if_closed();
                    }
                    _ => {}
                }
            }
            TranslateEvent::Phase { session, phase } if self.translate_run_is(session) => {
                if let Some(run) = self.translate.borrow_mut().run.as_mut() {
                    if phase == TPhase::Preparing || phase == TPhase::Downloading {
                        run.percent = 0;
                    }
                    run.phase = phase;
                }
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
                self.translate_show_track(srt, true)
            }
            TranslateEvent::NoticeAccepted { session, notice }
                if self.translate_run_is(session) =>
            {
                let mut settings = self.controller.settings();
                if !settings.translation_notice.contains(&notice) {
                    settings.translation_notice.push(notice);
                    self.controller.update_settings(settings);
                }
            }
            TranslateEvent::Finished { session, outcome } if self.translate_run_is(session) => {
                let run = self.translate.borrow_mut().run.take();
                let generated =
                    run.and_then(|r| r.generated.map(|key| Follow { path: r.path, key }));
                match outcome {
                    TOutcome::Complete => self.osd(
                        || strings::text(Key::OsdTranslateDone).to_string(),
                        theme::OSD_HOLD,
                    ),
                    // Caught up with generated text that is not growing: starts again when it does.
                    TOutcome::UpTo => self.translate.borrow_mut().follow = generated,
                    TOutcome::Failed(fail) => {
                        self.osd(move || failure_message(fail), theme::OSD_HOLD_ERROR)
                    }
                    TOutcome::Cancelled | TOutcome::Declined => {}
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
                if let Some(srt) = again {
                    self.translate_show_track(srt, false);
                }
                self.refresh_menu_if_closed();
            }
            // Events of a run that is over.
            _ => {}
        }
    }

    /// Opens the dialog of the online service. The key is read from the keyring first, off the window thread.
    pub(super) fn translation_setup(self: &Rc<Self>) {
        if std::mem::replace(&mut self.translate.borrow_mut().setting_up, true) {
            return;
        }
        let settings = self.controller.settings();
        let initial = translation_dialog::initial_form(&settings);
        // Only a service that was saved has a key.
        let saved = settings.translation_service.is_some();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let initial = gio::spawn_blocking(move || {
                let mut initial = initial;
                if saved {
                    initial.key =
                        keyring::load(&initial.service, &initial.address).unwrap_or_default();
                }
                initial
            })
            .await;
            alive(&weak, |i| match initial {
                Ok(initial) => {
                    let weak = Rc::downgrade(i);
                    translation_dialog::show(&i.window, initial, move |saved| {
                        alive(&weak, |i| i.translation_setup_done(saved))
                    });
                }
                Err(_) => i.translate.borrow_mut().setting_up = false,
            });
        });
    }

    fn translation_setup_done(self: &Rc<Self>, form: Option<Form>) {
        // A saved form keeps the setup busy until the keyring answered: opening it again before
        // would show the old settings, and two saves could finish out of order.
        match form {
            Some(form) if form.is_usable() => self.translation_save(form),
            _ => self.translate.borrow_mut().setting_up = false,
        }
    }

    /// The dialog was saved: the key goes into the keyring, then the service into the settings.
    /// Only when the new key is stored (or cleared) do the settings change and the old key go; if the
    /// keyring refuses, the old service and key stay as they were.
    fn translation_save(self: &Rc<Self>, form: Form) {
        let settings = self.controller.settings();
        // The key belongs to this service and address; the one of the pair that was set up before goes.
        let old = settings.translation_service.clone().map(|id| {
            let preset = service::find(&id)
                .map(|p| p.address.to_string())
                .unwrap_or_default();
            (id, settings.translation_address.clone().unwrap_or(preset))
        });
        let old = old.filter(|(id, address)| {
            Form {
                service: id.clone(),
                address: address.clone(),
                ..Form::default()
            }
            .pair()
                != form.pair()
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let saved = form.clone();
            let stored = gio::spawn_blocking(move || {
                let key = saved.key.trim();
                replace_key(
                    || {
                        if key.is_empty() {
                            keyring::delete(&saved.service, &saved.address)
                        } else {
                            keyring::save(&saved.service, &saved.address, key)
                        }
                    },
                    || {
                        if let Some((old_service, old_address)) = old
                            && let Err(e) = keyring::delete(&old_service, &old_address)
                        {
                            log::warn!("translate: {e}");
                        }
                    },
                )
            })
            .await
            .unwrap_or_else(|_| Err("the keyring task failed".to_string()));
            alive(&weak, |i| {
                i.translate.borrow_mut().setting_up = false;
                match stored {
                    Ok(()) => {
                        let mut settings = i.controller.settings();
                        settings.translation_service = Some(form.service.clone());
                        settings.translation_address = Some(form.address.trim().to_string());
                        settings.translation_model = Some(form.model.trim().to_string());
                        // A service was just set up: it is the one to use.
                        settings.translation_engine = TranslationEngine::Online;
                        i.controller.update_settings(settings);
                    }
                    Err(e) => {
                        log::warn!("translate: {e}");
                        i.osd(
                            || strings::text(Key::TranslationKeyNotSaved).to_string(),
                            theme::OSD_HOLD_ERROR,
                        );
                    }
                }
                i.refresh_settings_rows();
            });
        });
    }

    /// The window is closing: nothing may keep running.
    pub(super) fn translate_shutdown(self: &Rc<Self>) {
        self.translate_cancel(false);
    }
}

/// Stores the new key, and only when that worked drops the old service's key.
fn replace_key(
    store: impl FnOnce() -> Result<(), String>,
    drop_old: impl FnOnce(),
) -> Result<(), String> {
    store()?;
    drop_old();
    Ok(())
}

/// The stream and cache tag of the subtitle track `id` of the loaded file.
fn resolve_track_source(player: &Player, id: i64) -> Result<(TrackSource, String), String> {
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
    fn the_old_key_goes_only_after_the_new_one_is_stored() {
        let mut dropped = false;
        assert!(replace_key(|| Err("locked".into()), || dropped = true).is_err());
        assert!(!dropped, "a failed save keeps the old key");
        assert!(replace_key(|| Ok(()), || dropped = true).is_ok());
        assert!(dropped);
    }

    #[test]
    fn the_track_title_names_the_target_language() {
        strings::set_language(Lang::En);
        assert_eq!(track_title("it"), "Italian (translated)");
        assert_eq!(track_title("xx"), "XX (translated)");
    }

    #[test]
    fn the_failure_messages_name_the_reason() {
        strings::set_language(Lang::En);
        let key = failure_message(TFail::Service(logic::TranslateFail::KeyRefused));
        assert!(key.contains("401"), "{key}");
        assert_ne!(
            failure_message(TFail::Engine),
            failure_message(TFail::Source)
        );
        for lang in Lang::ALL {
            strings::set_language(*lang);
            for fail in [
                TFail::Engine,
                TFail::Source,
                TFail::Setup,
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
        assert_eq!(buttons_for(AskKind::Continue), Buttons::Continue);
        assert_eq!(buttons_for(AskKind::Ok), Buttons::OkCancel);
    }
}
