//! The generated and translated subtitles of the Mac app. What to do is decided by
//! `lanterna_core::speech::controller`, as in the other apps; here is what connects it to Swift, which
//! only draws: Swift reports the playback (`opening`, `loaded`, `tracks_changed`, `state_changed`),
//! reads `menu_state`, and implements [`SpeechHost`] to show messages and questions.
//!
//! Threading: every method can be called from any thread; the host is called from any thread too and
//! must hop to the main thread itself. What the controller asks for goes into a queue in the order it
//! was decided, and one thread at a time carries it out with nothing locked, so the host may call back.
//! Only the host's plain copies (`settings`, `interface_language`, `cast_active`) are read while the
//! controller is locked: an older copy must not arrive after a newer one.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};

use lanterna_core as lc;
use lanterna_core::speech::catalog;
use lanterna_core::speech::controller::{
    Abilities, Action, Controller, Input, Media, Playback, PlayerWork, Surroundings, TrackTitle,
};
use lanterna_core::speech::driver::{Driver, PlayerJob};

mod hardware;
mod messages;
mod types;

pub use hardware::*;
pub use types::*;

use crate::speech::logic::{self, TranslateAvail};
use crate::speech::platform::MacPlatform;
use crate::speech::{
    self, AskKind, Dirs, Events, Fail, Phase, Question, SpeechEvent, TPhase, TranslateEvent,
};
use crate::{Player, Settings, Track};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct State {
    controller: Controller,
    driver: Driver<MacPlatform>,
    panel_open: bool,
}

/// What is to be done, in the order it was decided.
#[derive(Default)]
struct Todo {
    actions: VecDeque<Action>,
    /// A thread is carrying one out, and goes on with the rest.
    busy: bool,
}

/// Whoever carries out the actions lets the next one do it, also after a panic.
struct Turn<'a>(&'a Mutex<Todo>);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        lock(self.0).busy = false;
    }
}

/// A command for the player, with the title of the track it adds.
type Job = (PlayerJob<MacPlatform>, String);

struct Shared {
    player: Arc<lc::Player>,
    host: Arc<dyn SpeechHost>,
    events: Arc<Events>,
    state: Mutex<State>,
    todo: Mutex<Todo>,
    /// The thread that runs the commands for the player, in order: some take a while.
    jobs: Sender<Job>,
    questions: Mutex<HashMap<u64, Question>>,
    next_question: AtomicU64,
}

/// The speech features of one window.
#[derive(uniffi::Object)]
pub struct SpeechController {
    shared: Arc<Shared>,
}

pub(crate) fn lc_track(t: &Track) -> lc::Track {
    lc::Track {
        id: t.id,
        kind: match t.kind {
            crate::TrackKind::Video => lc::TrackKind::Video,
            crate::TrackKind::Audio => lc::TrackKind::Audio,
            crate::TrackKind::Subtitle => lc::TrackKind::Subtitle,
        },
        title: t.title.clone(),
        lang: t.lang.clone(),
        codec: t.codec.clone(),
        default: t.default,
        forced: t.forced,
        external: t.external,
        albumart: t.albumart,
        image: false,
    }
}

impl Shared {
    fn new(
        player: Arc<lc::Player>,
        host: Arc<dyn SpeechHost>,
        dirs: Dirs,
        ffmpeg: Option<PathBuf>,
    ) -> Arc<Shared> {
        let events = Events::new();
        let platform = MacPlatform::new(Arc::clone(&events), ffmpeg);
        let (jobs, queue) = channel::<Job>();
        let shared = Arc::new(Shared {
            player: Arc::clone(&player),
            host,
            events: Arc::clone(&events),
            state: Mutex::new(State {
                controller: Controller::new(Abilities {
                    recognition: catalog::whisper_runtime().is_some(),
                    measuring: false,
                }),
                driver: Driver::new(platform, dirs),
                panel_open: false,
            }),
            todo: Mutex::default(),
            jobs,
            questions: Mutex::default(),
            next_question: AtomicU64::new(1),
        });
        spawn("lanterna-speech-player", move || {
            while let Ok((job, title)) = queue.recv() {
                quietly(|| job.run(&player, &title));
            }
        });
        // The events of the worker threads are handled on a thread of their own, in order.
        let (wake, woken) = channel::<()>();
        events.set_waker(move || {
            let _ = wake.send(());
        });
        let weak = Arc::downgrade(&shared);
        spawn("lanterna-speech-events", move || {
            while woken.recv().is_ok() {
                let Some(shared) = weak.upgrade() else { return };
                for event in shared.events.take() {
                    quietly(|| shared.tell(Input::Event(event)));
                }
            }
        });
        shared
    }

    /// Tells the controller what surrounds the subtitles, then `input`, and does what it asks for.
    fn tell(&self, input: Input) {
        let mut state = lock(&self.state);
        self.surroundings(&mut state);
        let actions = state.controller.on(input);
        self.done_with(state, actions);
    }

    /// The settings, the panels, the language or the cast changed.
    fn surroundings_changed(&self) {
        let mut state = lock(&self.state);
        self.surroundings(&mut state);
        self.done_with(state, Vec::new());
    }

    fn surroundings(&self, state: &mut State) {
        let settings = self.host.settings().into_core();
        let interface = self.host.interface_language();
        let around = Surroundings {
            settings: &settings,
            interface: &interface,
            casting: self.host.cast_active(),
            panel_open: state.panel_open,
        };
        let actions = state.controller.on(Input::Surroundings(around));
        // Into the queue at once: what follows is decided on top of it.
        lock(&self.todo).actions.extend(actions);
    }

    /// Queues `actions` while the controller is still locked, so that they keep their order, then
    /// carries out what is queued.
    fn done_with(&self, state: MutexGuard<State>, actions: Vec<Action>) {
        lock(&self.todo).actions.extend(actions);
        drop(state);
        loop {
            let action = {
                let mut todo = lock(&self.todo);
                if todo.busy {
                    return;
                }
                let Some(action) = todo.actions.pop_front() else {
                    return;
                };
                todo.busy = true;
                action
            };
            let _turn = Turn(&self.todo);
            self.act(action);
        }
    }

    /// The playback changed: several times a second, mostly with another position only.
    fn playback_changed(&self) {
        let mut state = lock(&self.state);
        let st = self.player.state();
        let playback = Playback {
            path: st.path.as_deref(),
            audio: st.audio_track,
            subtitle: st.subtitle_track,
            position: st.position,
        };
        state.driver.moved_to(st.position);
        if state.controller.notices(&playback) {
            self.surroundings(&mut state);
        }
        let actions = state.controller.on(Input::Playback(playback));
        self.done_with(state, actions);
    }

    fn act(&self, action: Action) {
        match action {
            Action::Work(work) => lock(&self.state).driver.work(work),
            Action::Player(work) => self.on_player(work),
            Action::Notice(notice) => self
                .host
                .message(messages::message(notice), notice.severity().into()),
            Action::Save(change) => {
                let mut settings = self.host.settings().into_core();
                change.apply(&mut settings);
                self.host.update_settings(Settings::from(settings));
            }
            Action::RefreshSettings => self.host.settings_changed(),
            Action::Ask(question) => {
                let id = self.next_question.fetch_add(1, Ordering::SeqCst);
                let (answers, text) = (question.kind.into(), question.text.clone());
                lock(&self.questions).insert(id, question);
                self.host.ask(id, answers, text, None);
            }
            Action::AskAutomatic { id, source, target } => self.host.auto_ask(id, source, target),
            Action::WithdrawQuestion { id } => self.host.auto_withdraw(id),
            Action::ConfirmDelete => self
                .host
                .confirm_delete(catalog::megabytes(self.space_used())),
            Action::Working(visible) => self.host.working_changed(visible),
        }
    }

    fn on_player(&self, work: PlayerWork) {
        let title = match work.title() {
            Some(TrackTitle::Generated(language)) => self.host.track_title(false, language.clone()),
            Some(TrackTitle::Translated(target)) => {
                self.host.track_title(true, Some(target.clone()))
            }
            None => String::new(),
        };
        let job = lock(&self.state).driver.job(work);
        // Without its thread the job is dropped here, and answers all the same.
        let _ = self.jobs.send((job, title));
    }

    fn space_used(&self) -> u64 {
        let models = lock(&self.state).driver.dirs().models.clone();
        catalog::space_used(&models)
    }

    fn menu_state(&self) -> SpeechMenuState {
        let state = lock(&self.state);
        let speech = &state.controller;
        SpeechMenuState {
            run: match speech.generation() {
                None => SpeechRunMenu::Idle,
                Some((Phase::Downloading(_), percent)) => SpeechRunMenu::Downloading {
                    percent: percent.into(),
                },
                Some((_, percent)) => SpeechRunMenu::Generating {
                    percent: percent.into(),
                },
            },
            language: self.host.settings().speech_language,
            can_generate: speech.can_generate(),
            translate_run: match speech.translation() {
                None => TranslateRunMenu::Idle,
                Some((TPhase::Downloading, percent)) => TranslateRunMenu::Downloading {
                    percent: percent.into(),
                },
                Some((_, percent)) => TranslateRunMenu::Translating {
                    percent: percent.into(),
                },
            },
            translate_target: speech.target(),
            translate: speech.translate_avail().into(),
        }
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(work) {
        log::warn!("speech: cannot start the thread {name}: {e}");
    }
}

/// A panic in one step must not end the handling of all the later ones.
fn quietly(step: impl FnOnce()) {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(step)).is_err() {
        log::error!("speech: a step panicked");
    }
}

#[uniffi::export]
impl SpeechController {
    /// `texts` are the interface texts the worker threads put into questions (see `strings`).
    #[uniffi::constructor]
    pub fn new(
        player: Arc<Player>,
        host: Arc<dyn SpeechHost>,
        texts: HashMap<String, String>,
        ffmpeg_path: Option<String>,
    ) -> Arc<SpeechController> {
        crate::strings::set_texts(texts);
        let ffmpeg = ffmpeg_path.filter(|p| !p.is_empty()).map(PathBuf::from);
        let shared = Shared::new(Arc::clone(&player.inner), host, Dirs::resolve(), ffmpeg);
        Arc::new(SpeechController { shared })
    }

    /// The texts changed (another interface language).
    pub fn set_texts(&self, texts: HashMap<String, String>) {
        crate::strings::set_texts(texts);
        self.shared.surroundings_changed();
    }

    // ----- the playback, as Swift reports it

    /// A file is about to be opened: what is on its way for the one before is stale.
    pub fn opening(&self) {
        let file = speech::file_changed();
        self.shared.tell(Input::Opening { file });
    }

    /// The file asked for did not open, and the one before plays on. `loading`: yet another one is on
    /// its way.
    pub fn open_refused(&self, loading: bool) {
        self.shared.tell(Input::OpenRefused { loading });
    }

    /// A file was loaded.
    pub fn loaded(&self, media: SpeechMedia) {
        let file = speech::file_changed();
        let media = Media {
            local: logic::is_local_file(&media.path),
            path: media.path,
            duration: media.duration,
            speech: media.speech,
            tracks: media.tracks.iter().map(lc_track).collect(),
        };
        let loading = false;
        self.shared.tell(Input::Loaded {
            file,
            media,
            loading,
        });
    }

    /// Nothing is loaded any more.
    pub fn closed(&self) {
        let file = speech::file_changed();
        self.shared.tell(Input::Closed { file });
    }

    /// The track list of the loaded file changed.
    pub fn tracks_changed(&self, tracks: Vec<Track>) {
        let tracks: Vec<lc::Track> = tracks.iter().map(lc_track).collect();
        self.shared.tell(Input::Tracks(&tracks));
        self.shared.playback_changed();
    }

    /// The playback state changed (position, audio track, subtitle track).
    pub fn state_changed(&self) {
        self.shared.playback_changed();
    }

    /// The window is closing: nothing may keep running.
    pub fn shutdown(&self) {
        self.shared.tell(Input::Shutdown);
    }

    /// The settings of the app, or the cast, changed.
    pub fn surroundings_changed(&self) {
        self.shared.surroundings_changed();
    }

    /// The settings panel opened or closed: no question is asked over it.
    pub fn settings_open_changed(&self, open: bool) {
        lock(&self.shared.state).panel_open = open;
        self.shared.surroundings_changed();
    }

    // ----- the menu

    /// The track the shown translation was made from, when the shown subtitle is a translation: the second
    /// subtitle can show it next to the translation.
    pub fn translation_original(&self) -> Option<i64> {
        lock(&self.shared.state).controller.translation_original()
    }

    pub fn menu_state(&self) -> SpeechMenuState {
        self.shared.menu_state()
    }

    /// "Generate subtitles…" or "Stop".
    pub fn toggle_generation(&self) {
        self.shared.tell(Input::ToggleGeneration);
    }

    /// The spoken language: a code, or `None` to detect.
    pub fn set_spoken_language(&self, language: Option<String>) {
        let mut settings = self.shared.host.settings();
        if settings.speech_language != language {
            settings.speech_language = language;
            self.shared.host.update_settings(settings);
            self.shared.surroundings_changed();
        }
    }

    /// "Translate into …" or "Stop translating".
    pub fn toggle_translation(&self) {
        self.shared.tell(Input::ToggleTranslation);
    }

    // ----- automatic translation

    /// The answer to `SpeechHost::auto_ask`: `never` is the "Don't ask again" box. A question closed by
    /// `auto_withdraw` is answered too, with "no".
    pub fn answer_auto(&self, id: u64, yes: bool, never: bool) {
        let answered = TranslateEvent::Answered { id, yes, never };
        self.shared
            .tell(Input::Event(SpeechEvent::Translate(answered)));
    }

    /// The user picked a subtitle track (or none) by hand. Call it before the choice is made.
    pub fn user_chose_subtitle(&self) {
        self.shared.tell(Input::UserChoseSubtitle);
    }

    /// The "translate automatically" switch of the settings was turned on or off. Call it before the
    /// host gives the changed settings.
    pub fn translate_auto_changed(&self, on: bool) {
        self.shared.tell(Input::AutomaticOption(on));
    }

    // ----- questions and the settings rows

    /// The answer to a question the host was given.
    pub fn answer(&self, id: u64, yes: bool) {
        if let Some(question) = lock(&self.shared.questions).remove(&id) {
            question.answer(yes);
        }
    }

    /// Bytes the downloaded engines and models use.
    pub fn space_used(&self) -> u64 {
        self.shared.space_used()
    }

    /// The folder of the downloaded engines and models.
    pub fn models_folder(&self) -> String {
        let state = lock(&self.shared.state);
        state.driver.dirs().models.to_string_lossy().into_owned()
    }

    /// The Delete button of the settings: refused while a run uses the models, else the host asks.
    pub fn delete_models(&self) {
        self.shared.tell(Input::DeleteModels);
    }

    /// The answer to `SpeechHost::confirm_delete`.
    pub fn answer_delete(&self, yes: bool) {
        self.shared
            .tell(Input::Event(SpeechEvent::DeleteAnswer(yes)));
    }
}

#[cfg(test)]
mod tests;
