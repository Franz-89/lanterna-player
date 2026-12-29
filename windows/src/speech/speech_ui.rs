//! Generated and translated subtitles on the application side. What to do is decided by
//! [`lanterna_core::subtitles::controller`]: this file tells it what happens, carries out what it asks
//! for, and owns the words (`words.rs`) and the dialogs. Everything here is quick; the work runs on the
//! threads of the core and only sends events.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use lanterna_core::speech::catalog;
use lanterna_core::speech::model_policy;
use lanterna_core::speech::runner::Runner;
use lanterna_core::subtitles::controller::{
    Abilities, Action, Controller, Input, Media, Playback, PlayerWork, Surroundings,
};
use lanterna_core::subtitles::driver::Driver;
use lanterna_core::transcript::controller::{Input as TranscriptInput, Owner, owner};
use lanterna_core::{MediaInfo, MediaProfile, Track};
use windows::Win32::Foundation::HWND;

use crate::app::App;
use crate::dialogs::{self, Buttons};
use crate::menus::menu::{SpeechMenu, SpeechRun, TranslateMenu, TranslateRun};
use crate::panels::settings::settings_panel::ModelsView;
use crate::speech::platform::WindowsPlatform;
use crate::speech::{self, Dirs, Phase, SpeechEvent, TPhase, TranslateEvent, logic};
use crate::strings::{self, Key};
use crate::video::engine::{CoreEvent, Events};
use lanterna_core::speech::host;

pub(crate) mod words;

pub(crate) struct SpeechUi {
    controller: Controller,
    driver: Driver<WindowsPlatform>,
    /// The offer to translate that is on screen, and what closes it.
    offer: Option<(u64, Arc<AtomicBool>)>,
}

impl SpeechUi {
    /// `measuring`: a session that only measures itself (nothing is looked up or offered).
    pub(crate) fn new(dirs: Dirs, events: &Arc<Events>, owner: HWND, measuring: bool) -> SpeechUi {
        SpeechUi {
            controller: Controller::new(Abilities {
                recognition: true,
                measuring,
            }),
            driver: Driver::new(WindowsPlatform::new(Arc::clone(events), owner), dirs),
            offer: None,
        }
    }

    pub(crate) fn dirs(&self) -> &Dirs {
        self.driver.dirs()
    }

    /// The one runner of the window: the transcript of an audio file uses it too.
    pub(crate) fn runner(&mut self) -> &mut Runner<WindowsPlatform> {
        self.driver.runner()
    }

    /// Subtitles can be generated for the open file.
    pub(crate) fn can_generate(&self) -> bool {
        self.controller.can_generate()
    }

    /// The models are being deleted.
    pub(crate) fn deleting(&self) -> bool {
        self.controller.deleting()
    }

    /// An automatic translation is on and what is being watched is not translated yet.
    pub(crate) fn working(&self) -> bool {
        self.controller.working()
    }
}

impl App {
    // ------------------------------------------------------------------ what happens

    /// Tells the controller what surrounds the subtitles, then `input`, and does what it asks for.
    pub(crate) fn speech_tell(&mut self, input: Input) {
        self.speech_surroundings_changed();
        let actions = self.speech.controller.on(input);
        self.speech_do(actions);
    }

    /// The settings, the panels or the cast changed.
    pub(crate) fn speech_surroundings_changed(&mut self) {
        self.subtitle_surroundings();
        self.transcript_surroundings();
    }

    /// What surrounds the subtitles, the transcript's use of the models included.
    pub(crate) fn subtitle_surroundings(&mut self) {
        let busy = self.transcript.busy();
        self.transcript.reported_busy = busy;
        let around = Surroundings {
            settings: &self.settings,
            interface: strings::language().code(),
            casting: self.cast_active(),
            panel_open: self.settings_open,
            models_in_use: busy,
        };
        let actions = self.speech.controller.on(Input::Surroundings(around));
        self.speech_do(actions);
    }

    /// "Generate subtitles", "Translate" or their stop. The tracks the window shows may be picks that
    /// the player has not made yet: the controller works on those. It is not told at the pick itself,
    /// because an older report of the player may still come and look like a switch back.
    pub(crate) fn speech_toggle(&mut self, input: Input) {
        let running = |app: &App| match input {
            Input::ToggleGeneration => app.speech.controller.generation().is_some(),
            _ => app.speech.controller.translation().is_some(),
        };
        let before = running(self);
        self.speech_state();
        // The pick alone may have done it: the generation follows the audio.
        if running(self) == before {
            self.speech_tell(input);
        }
    }

    /// The user turned the option of the automatic translation on or off. The controller hears of the
    /// setting from this, not before it: a run it starts belongs to the opt-in.
    pub(crate) fn speech_automatic_option(&mut self, on: bool) {
        let actions = self.speech.controller.on(Input::AutomaticOption(on));
        self.speech_do(actions);
    }

    /// Another file was asked for.
    pub(crate) fn speech_opening(&mut self) {
        let file = speech::file_changed();
        self.speech_tell(Input::Opening { file });
        self.transcript_tell(TranscriptInput::Opening { file });
    }

    /// The file asked for does not open: the one before plays on, if there was one.
    pub(crate) fn speech_open_refused(&mut self) {
        let loading = self.loading;
        self.speech_tell(Input::OpenRefused { loading });
        self.transcript_tell(TranscriptInput::OpenRefused { loading });
    }

    pub(crate) fn speech_loaded(&mut self, info: &MediaInfo) {
        let media = Media {
            path: info.path.clone(),
            duration: info.duration,
            local: logic::is_local_file(&info.path),
            speech: MediaProfile::for_info(info).speech,
            tracks: info.tracks.clone(),
        };
        let file = speech::file_changed();
        let loaded = Input::Loaded {
            file,
            media,
            loading: false,
        };
        // The feature whose runs stop is told first: the other one may then start its own.
        if MediaProfile::for_info(info).transcript {
            self.speech_tell(loaded);
            self.transcript_loaded(file, info);
        } else {
            self.transcript_loaded(file, info);
            self.speech_tell(loaded);
        }
    }

    /// Nothing is loaded any more.
    pub(crate) fn speech_closed(&mut self) {
        let file = speech::file_changed();
        self.speech_tell(Input::Closed { file });
        self.transcript_closed(file);
    }

    pub(crate) fn speech_tracks_changed(&mut self, tracks: &[Track]) {
        self.speech_tell(Input::Tracks(tracks));
    }

    /// The playback state changed: several times a second, mostly with another position only.
    pub(crate) fn speech_state(&mut self) {
        let path = self.st.path.clone();
        let playback = Playback {
            path: path.as_deref(),
            audio: self.st.audio_track,
            subtitle: self.st.subtitle_track,
            position: self.st.position,
        };
        self.speech.driver.moved_to(playback.position);
        if self.speech.controller.notices(&playback) {
            self.speech_surroundings_changed();
        }
        let actions = self.speech.controller.on(Input::Playback(playback));
        self.speech_do(actions);
        self.transcript_state();
    }

    pub(crate) fn on_speech_event(&mut self, event: SpeechEvent) {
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

    /// The window is closing: nothing may keep running.
    pub(crate) fn speech_shutdown(&mut self) {
        self.transcript_tell(TranscriptInput::Shutdown);
        self.speech_tell(Input::Shutdown);
    }

    // ------------------------------------------------------------------ what is to be done

    fn speech_do(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Work(work) => self.speech.driver.work(work),
                Action::Player(work) => self.speech_on_player(work),
                Action::Notice(notice) => self.osd(words::notice(notice)),
                Action::Save(change) => {
                    change.apply(&mut self.settings);
                    self.commit_settings(true);
                }
                Action::RefreshSettings => self.refresh_settings_rows(),
                // The threads show their questions themselves: a dialog runs on the thread that asks.
                Action::Ask(question) => question.answer(false),
                Action::AskAutomatic { id, source, target } => {
                    self.speech_offer(id, &source, &target);
                }
                Action::WithdrawQuestion { id } => {
                    if let Some((_, stop)) = self.speech.offer.as_ref().filter(|o| o.0 == id) {
                        stop.store(true, Ordering::SeqCst);
                    }
                }
                Action::ConfirmDelete => self.speech_confirm_delete(),
                Action::Working(_) => self.sync_working(),
            }
        }
        if self.speech.deleting() != self.transcript.reported_deleting {
            self.transcript_surroundings();
        }
    }

    /// On the player's thread, after any file load queued before it.
    fn speech_on_player(&mut self, work: PlayerWork) {
        let title = work.title().map(words::track_title).unwrap_or_default();
        let job = self.speech.driver.job(work);
        self.engine.run("generated subtitles", move |p| {
            job.run(p, &title);
            Ok(())
        });
    }

    fn speech_offer(&mut self, id: u64, source: &str, target: &str) {
        let stop = Arc::new(AtomicBool::new(false));
        self.speech.offer = Some((id, Arc::clone(&stop)));
        let text = words::offer(source, target);
        let never_label = strings::text(Key::TranslateAskNever);
        self.speech_dialog(
            move |owner| {
                let buttons = Buttons::Translate;
                let answer =
                    dialogs::ask_with_check(owner, &text, buttons, never_label, Some(&stop));
                SpeechEvent::Translate(TranslateEvent::Answered {
                    id,
                    yes: answer.0,
                    never: answer.1,
                })
            },
            SpeechEvent::Translate(TranslateEvent::Answered {
                id,
                yes: false,
                never: false,
            }),
        );
    }

    fn speech_confirm_delete(&mut self) {
        let size = catalog::megabytes(self.speech_space()).to_string();
        let text = strings::text_with(Key::SpeechDeleteConfirm, &[("size", &size)]);
        self.speech_dialog(
            move |owner| SpeechEvent::DeleteAnswer(dialogs::ask(owner, &text, Buttons::YesNo)),
            SpeechEvent::DeleteAnswer(false),
        );
    }

    /// Shows a dialog on a thread of its own and reports what it says; `unasked` when it cannot.
    fn speech_dialog(
        &self,
        ask: impl FnOnce(HWND) -> SpeechEvent + Send + 'static,
        unasked: SpeechEvent,
    ) {
        let (events, owner) = (Arc::clone(&self.events), self.hwnd.0 as isize);
        let spawned = std::thread::Builder::new()
            .name("lanterna-speech-ask".into())
            .spawn(move || events.push(CoreEvent::Speech(ask(HWND(owner as *mut _)))));
        if let Err(e) = spawned {
            log::warn!("speech: cannot start the dialog: {e}");
            self.events.push(CoreEvent::Speech(unasked));
        }
    }

    // ------------------------------------------------------------------ what the window shows

    /// A question about the open file waits for its answer.
    pub(crate) fn speech_asks(&self) -> bool {
        self.speech.controller.asks() || self.transcript.asks()
    }

    /// Bytes the speech models use on the disk.
    pub(crate) fn speech_space(&self) -> u64 {
        catalog::space_used(&self.speech.dirs().models)
    }

    pub(crate) fn speech_menu_state(&self) -> SpeechMenu {
        let run = match self.speech.controller.generation() {
            None => SpeechRun::Idle,
            Some((Phase::Downloading(_), percent)) => SpeechRun::Downloading(percent),
            Some((_, percent)) => SpeechRun::Generating(percent),
        };
        SpeechMenu {
            run,
            language: self.settings.speech_language.clone(),
            can_generate: self.speech.can_generate(),
        }
    }

    pub(crate) fn translate_menu_state(&self) -> TranslateMenu {
        let run = match self.speech.controller.translation() {
            None => TranslateRun::Idle,
            Some((TPhase::Downloading, percent)) => TranslateRun::Downloading(percent),
            Some((_, percent)) => TranslateRun::Translating(percent),
        };
        TranslateMenu {
            run,
            language: words::language_name(&self.speech.controller.target()),
            avail: self.speech.controller.translate_avail(),
        }
    }

    pub(crate) fn speech_set_language(&mut self, language: Option<String>) {
        if self.settings.speech_language != language {
            self.settings.speech_language = language;
            self.commit_settings(false);
        }
    }

    /// The track the selected translation was made from, when the player still lists it.
    pub(crate) fn translation_original(&self) -> Option<i64> {
        self.speech.controller.translation_original()
    }

    /// What the settings show about the graphics card and the processor.
    pub(crate) fn models_view(&self) -> ModelsView {
        let speech = &self.speech.controller;
        let check = model_policy::effective_cpu_check(
            &model_policy::DebugOverrides::from_env(),
            self.settings.translation_cpu_check.as_ref(),
            speech.session_check(),
        );
        ModelsView::from_hardware(speech.hardware().cloned(), host::available_ram(), check)
            .with_calibrating(speech.calibrating())
    }
}
