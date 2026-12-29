//! Generated and translated subtitles on the window side. What to do is decided by
//! [`lanterna_core::subtitles::controller`]: this file tells it what happens, carries out what it asks
//! for, and owns the words (`words.rs`), the dialogs and the indicator (`indicator.rs`). Everything here is
//! quick; the work runs on the threads of the core and only sends events.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gtk::glib;
use lanterna_core::media::address;
use lanterna_core::speech::catalog;
use lanterna_core::speech::host;
use lanterna_core::speech::model_policy;
use lanterna_core::speech::runner::Runner;
use lanterna_core::subtitles::controller::{
    Abilities, Action, Change, Controller, Input, Media, Notice, Playback, PlayerWork, Severity,
    Surroundings, Work,
};
use lanterna_core::subtitles::driver::Driver;
use lanterna_core::transcript::controller::{Input as TranscriptInput, Owner, owner};
use lanterna_core::{MediaInfo, MediaProfile, Settings};

use crate::app::state::{Inner, alive};
use crate::dialogs::confirm;
use crate::dialogs::confirm::Buttons;
use crate::i18n;
use crate::i18n::Key;
use crate::menus::{SpeechMenu, SpeechRun, TranslateMenu, TranslateRun};
use crate::panels::settings::ModelsView;
use crate::speech::logic;
use crate::speech::platform::LinuxPlatform;
use crate::speech::{self, Dirs, Events, Phase, Question, SpeechEvent, TPhase, TranslateEvent};
use crate::theme;

mod indicator;
pub(crate) mod words;

pub(crate) struct SpeechUi {
    controller: Controller,
    driver: Driver<LinuxPlatform>,
    /// What the threads of the feature report.
    events: Arc<Events>,
    /// The offer to translate that is on screen, and what closes it.
    offer: Option<(u64, Arc<AtomicBool>)>,
    /// The timer of the indicator runs.
    working_timer: bool,
    closed: bool,
    /// The user was told that subtitles cannot be saved next to the video (once per session).
    save_refusal_told: bool,
}

impl SpeechUi {
    /// `measuring`: a session that keeps nothing (nothing is looked up or offered).
    pub(crate) fn new(dirs: Dirs, measuring: bool) -> SpeechUi {
        let events = Events::new();
        SpeechUi {
            controller: Controller::new(Abilities {
                recognition: true,
                measuring,
            }),
            driver: Driver::new(LinuxPlatform::new(Arc::clone(&events)), dirs),
            events,
            offer: None,
            working_timer: false,
            closed: false,
            save_refusal_told: false,
        }
    }

    pub(crate) fn dirs(&self) -> &Dirs {
        self.driver.dirs()
    }

    /// The speech models are being deleted.
    pub(crate) fn deleting(&self) -> bool {
        self.controller.deleting()
    }

    /// The runner, which the subtitles and the transcript share.
    pub(crate) fn runner(&mut self) -> &mut Runner<LinuxPlatform> {
        self.driver.runner()
    }
}

type Sink = Rc<dyn Fn(SpeechEvent)>;

thread_local! {
    /// What the main thread does with an event of the feature.
    static SINK: RefCell<Option<Sink>> = const { RefCell::new(None) };
}

/// Hands the queued events to the sink (main thread).
fn deliver(events: &Events) {
    let queued = events.take();
    let Some(sink) = SINK.with(|s| s.borrow().clone()) else {
        return;
    };
    for event in queued {
        sink(event);
    }
}

impl Inner {
    /// Connects the events of the feature to the window (main thread, once).
    pub(crate) fn install_speech(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        SINK.with(|s| {
            *s.borrow_mut() = Some(Rc::new(move |event| {
                alive(&weak, |i| i.on_speech_event(event))
            }))
        });
        let events = Arc::clone(&self.speech.borrow().events);
        let listening = Arc::downgrade(&events);
        events.set_waker(move || {
            if let Some(events) = listening.upgrade() {
                glib::idle_add_once(move || deliver(&events));
            }
        });
    }

    fn on_speech_event(self: &Rc<Self>, event: SpeechEvent) {
        if event == SpeechEvent::Translate(TranslateEvent::CredentialsCleaned) {
            let mut settings = self.controller.settings();
            if !settings.credentials_cleaned {
                settings.credentials_cleaned = true;
                self.controller.update_settings(settings);
            }
            return;
        }
        match owner(&event) {
            Owner::Subtitles => self.speech_tell(Input::Event(event)),
            Owner::Transcript => self.transcript_event(event),
            Owner::Both => {
                self.speech_tell(Input::Event(event.clone()));
                self.transcript_event(event);
            }
        }
        // The bar offers the generation and its panel shows the percentage, also while the video is paused.
        self.sync_bar();
    }

    // ------------------------------------------------------------------ what happens

    /// Tells the controller what surrounds the subtitles, then `input`, and does what it asks for.
    pub(crate) fn speech_tell(self: &Rc<Self>, input: Input) {
        let mut actions = self.speech_surroundings();
        actions.extend(self.speech.borrow_mut().controller.on(input));
        self.speech_do(actions);
    }

    /// The settings, the panels or the cast changed.
    pub(crate) fn speech_surroundings_changed(self: &Rc<Self>) {
        self.subtitle_surroundings();
        self.transcript_surroundings();
        // The words on the panel follow the settings also when nothing else changed.
        self.transcript_refresh();
    }

    /// Tells the subtitles alone, also whether the transcript is at work.
    pub(crate) fn subtitle_surroundings(self: &Rc<Self>) {
        let actions = self.speech_surroundings();
        self.speech_do(actions);
    }

    fn speech_surroundings(&self) -> Vec<Action> {
        let settings = self.controller.settings();
        let busy = {
            let mut transcript = self.transcript.borrow_mut();
            transcript.reported_busy = transcript.busy();
            transcript.reported_busy
        };
        let around = Surroundings {
            settings: &settings,
            interface: i18n::language().code(),
            casting: self.cast_active(),
            panel_open: self.panel_open(),
            models_in_use: busy,
        };
        self.speech
            .borrow_mut()
            .controller
            .on(Input::Surroundings(around))
    }

    /// Another file was asked for.
    pub(crate) fn speech_opening(self: &Rc<Self>) {
        let file = speech::file_changed();
        self.speech_tell(Input::Opening { file });
        self.transcript_tell(TranscriptInput::Opening { file });
    }

    /// The file asked for does not open: the one before plays on, if there was one.
    pub(crate) fn speech_open_refused(self: &Rc<Self>) {
        let loading = self.s.borrow().loading > 0;
        self.speech_tell(Input::OpenRefused { loading });
        self.transcript_tell(TranscriptInput::OpenRefused { loading });
    }

    pub(crate) fn speech_loaded(self: &Rc<Self>, info: &MediaInfo) {
        let media = Media {
            path: info.path.clone(),
            duration: info.duration,
            local: logic::is_local_file(&info.path),
            speech: MediaProfile::for_info(info).speech,
            tracks: self.controller.tracks(),
        };
        let file = speech::file_changed();
        let loading = self.s.borrow().loading > 0;
        let loaded = Input::Loaded {
            file,
            media,
            loading,
        };
        // An audio file: the subtitles let go of the video's text first, and the other way round.
        if MediaProfile::for_info(info).transcript {
            self.speech_tell(loaded);
            self.transcript_loaded(file, info);
        } else {
            self.transcript_loaded(file, info);
            self.speech_tell(loaded);
        }
    }

    /// Nothing is loaded any more.
    pub(crate) fn speech_closed(self: &Rc<Self>) {
        let file = speech::file_changed();
        self.speech_tell(Input::Closed { file });
        self.transcript_closed(file);
    }

    pub(crate) fn speech_tracks_changed(self: &Rc<Self>) {
        let tracks = self.controller.tracks();
        self.speech_tell(Input::Tracks(&tracks));
    }

    /// The playback state changed: several times a second, mostly with another position only.
    pub(crate) fn speech_state(self: &Rc<Self>) {
        let st = self.controller.state();
        let playback = Playback {
            path: st.path.as_deref(),
            audio: st.audio_track,
            subtitle: st.subtitle_track,
            position: st.position,
        };
        let (input, notices) = {
            let speech = self.speech.borrow();
            speech.driver.moved_to(st.position);
            let notices = speech.controller.notices(&playback);
            (Input::Playback(playback), notices)
        };
        if notices {
            self.speech_tell(input);
        } else {
            let actions = self.speech.borrow_mut().controller.on(input);
            self.speech_do(actions);
        }
        self.transcript_state();
    }

    /// The window is closing: nothing may keep running.
    pub(crate) fn speech_shutdown(self: &Rc<Self>) {
        self.transcript_shutdown();
        self.speech_tell(Input::Shutdown);
        self.speech.borrow_mut().closed = true;
    }

    // ------------------------------------------------------------------ what is to be done

    fn speech_do(self: &Rc<Self>, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Work(work) => {
                    let work = self.speech_with_folder(work);
                    self.speech.borrow_mut().driver.work(work);
                }
                Action::Player(work) => self.speech_on_player(work),
                Action::Notice(notice) => self.speech_notice(notice),
                Action::Save(change) => self.speech_save(change),
                Action::RefreshSettings => self.refresh_settings_rows(),
                Action::Ask(question) => self.speech_ask(question),
                Action::AskAutomatic { id, source, target } => {
                    self.speech_offer(id, &source, &target)
                }
                Action::WithdrawQuestion { id } => {
                    if let Some((_, stop)) =
                        self.speech.borrow().offer.as_ref().filter(|o| o.0 == id)
                    {
                        stop.store(true, Ordering::SeqCst);
                    }
                }
                Action::ConfirmDelete => self.speech_confirm_delete(),
                Action::Working(_) => self.sync_working(),
            }
        }
        let deleting = self.speech.borrow().deleting();
        if deleting != self.transcript.borrow().reported_deleting {
            self.transcript_surroundings();
        }
    }

    /// On the player's command queue, after any file load queued before it, so a swap never
    /// interleaves with an open or another track command.
    fn speech_on_player(self: &Rc<Self>, work: PlayerWork) {
        let title = work.title().map(words::track_title).unwrap_or_default();
        let job = self.speech.borrow().driver.job(work);
        self.controller
            .on_player("generated subtitles", move |player| job.run(player, &title));
    }

    pub(crate) fn speech_notice(self: &Rc<Self>, notice: Notice) {
        match notice.severity() {
            Severity::Info => self.osd(move || words::notice(notice), theme::OSD_HOLD),
            Severity::Warning => self.osd_warning(move || words::notice(notice)),
            Severity::Error => self.osd_error(move || words::notice(notice)),
        }
    }

    fn speech_save(&self, change: Change) {
        let mut settings = self.controller.settings();
        change.apply(&mut settings);
        self.controller.update_settings(settings);
    }

    pub(crate) fn speech_ask(&self, question: Question) {
        let text = question.text.clone();
        let buttons = words::buttons_for(question.kind);
        let withdrawn = Arc::clone(question.withdrawn());
        confirm::ask_unless_withdrawn(&self.window, &text, buttons, withdrawn, move |yes| {
            question.answer(yes)
        });
    }

    fn speech_offer(&self, id: u64, source: &str, target: &str) {
        let stop = Arc::new(AtomicBool::new(false));
        self.speech.borrow_mut().offer = Some((id, Arc::clone(&stop)));
        let events = Arc::clone(&self.speech.borrow().events);
        confirm::ask_with_check(
            &self.window,
            &words::offer(source, target),
            i18n::text(Key::TranslateAskNever),
            Buttons::Translate,
            stop,
            move |yes, never| {
                let answered = TranslateEvent::Answered { id, yes, never };
                events.push(SpeechEvent::Translate(answered));
            },
        );
    }

    fn speech_confirm_delete(&self) {
        let size = catalog::megabytes(self.speech_space()).to_string();
        let text = i18n::text_with(Key::SpeechDeleteConfirm, &[("size", &size)]);
        let events = Arc::clone(&self.speech.borrow().events);
        confirm::ask(&self.window, &text, Buttons::YesNo, move |yes| {
            events.push(SpeechEvent::DeleteAnswer(yes));
        });
    }

    /// The finished subtitles are saved next to the video unless its folder cannot be written (a
    /// Flatpak sees the user's folders read-only). Saying so is done once, as the file would not
    /// appear and nothing else would tell.
    fn speech_with_folder(self: &Rc<Self>, mut work: Work) -> Work {
        let (media, save, tell) = match &mut work {
            Work::Generate {
                request,
                save_next_to_video,
            } => (&request.media, save_next_to_video, true),
            Work::Translate {
                request,
                save_next_to_video,
            } => (&request.media, save_next_to_video, !request.silent),
            _ => return work,
        };
        if *save && !can_save_next_to(media) {
            *save = false;
            if tell && !std::mem::replace(&mut self.speech.borrow_mut().save_refusal_told, true) {
                self.osd_warning(|| i18n::text(Key::OsdSubtitlesNotSaved).to_string());
            }
        }
        work
    }

    // ------------------------------------------------------------------ what the window shows

    /// A question about the open file waits for its answer.
    pub(crate) fn speech_asks(&self) -> bool {
        self.speech.borrow().controller.asks() || self.transcript.borrow().asks()
    }

    /// Bytes the speech models use on the disk.
    pub(crate) fn speech_space(&self) -> u64 {
        catalog::space_used(&self.speech.borrow().dirs().models)
    }

    /// Subtitles can be generated for the open file.
    pub(crate) fn can_generate_subtitles(&self) -> bool {
        self.speech.borrow().controller.can_generate()
    }

    pub(crate) fn speech_menu_state(&self) -> SpeechMenu {
        let speech = self.speech.borrow();
        let run = match speech.controller.generation() {
            None => SpeechRun::Idle,
            Some((Phase::Downloading(_), percent)) => SpeechRun::Downloading(percent),
            Some((_, percent)) => SpeechRun::Generating(percent),
        };
        let language = self.controller.settings().speech_language;
        SpeechMenu {
            run,
            language,
            can_generate: speech.controller.can_generate(),
        }
    }

    pub(crate) fn translate_menu_state(&self) -> TranslateMenu {
        let speech = self.speech.borrow();
        let run = match speech.controller.translation() {
            None => TranslateRun::Idle,
            Some((TPhase::Downloading, percent)) => TranslateRun::Downloading(percent),
            Some((_, percent)) => TranslateRun::Translating(percent),
        };
        TranslateMenu {
            run,
            language: words::language_name(&speech.controller.target()),
            avail: speech.controller.translate_avail(),
        }
    }

    pub(crate) fn speech_set_language(self: &Rc<Self>, language: Option<String>) {
        let mut settings = self.controller.settings();
        if settings.speech_language != language {
            settings.speech_language = language;
            self.controller.update_settings(settings);
            self.speech_surroundings_changed();
        }
    }

    /// The track the selected translation was made from, when the player still lists it.
    pub(crate) fn translation_original(&self) -> Option<i64> {
        self.speech.borrow().controller.translation_original()
    }

    /// What the settings show about the graphics card and the processor.
    pub(crate) fn models_view_for(&self, settings: &Settings) -> ModelsView {
        let speech = self.speech.borrow();
        let check = model_policy::effective_cpu_check(
            &model_policy::DebugOverrides::from_env(),
            settings.translation_cpu_check.as_ref(),
            speech.controller.session_check(),
        );
        ModelsView::from_hardware(
            speech.controller.hardware().cloned(),
            host::available_ram(),
            check,
        )
        .with_calibrating(speech.controller.calibrating())
    }

    /// Removes, once, the keys that older versions kept in the keyring for the online translation
    /// services. Off the window thread (the keyring may ask or wait); only a cleanup of the real
    /// schema is remembered, and one that could not reach the keyring is tried again next start.
    pub(crate) fn install_credentials_cleanup(&self) {
        if self.controller.settings().credentials_cleaned {
            return;
        }
        let Some(schema) = crate::speech::keyring::schema_to_clean() else {
            return;
        };
        let events = Arc::clone(&self.speech.borrow().events);
        let spawned = std::thread::Builder::new()
            .name("lanterna-cred-cleanup".into())
            .spawn(move || match crate::speech::keyring::clear_all(&schema) {
                Ok(()) => {
                    log::info!("credentials cleanup: the old keys are removed");
                    if crate::speech::keyring::is_real(&schema) {
                        events.push(SpeechEvent::Translate(TranslateEvent::CredentialsCleaned));
                    }
                }
                Err(e) => log::warn!("credentials cleanup failed ({e}); will retry on next start"),
            });
        if let Err(e) = spawned {
            log::warn!("cannot start the credentials cleanup thread: {e}");
        }
    }
}

/// An address has no folder, and a path whose folder is not there is not judged either.
fn can_save_next_to(media: &Path) -> bool {
    media
        .parent()
        .filter(|d| address::from_path(media).is_none() && d.is_dir())
        .is_none_or(crate::platform::sandbox::folder_is_writable)
}
