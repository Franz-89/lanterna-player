//! The generated and translated subtitles of the Mac app. What to do is decided by
//! `lanterna_core::subtitles::controller`, as in the other apps; here is what connects it to Swift, which
//! only draws: Swift reports the playback (`opening`, `loaded`, `tracks_changed`, `state_changed`),
//! reads `menu_state`, and implements [`SpeechHost`] to show messages and questions.
//!
//! The transcript of an audio file (`crate::transcript`) lives here too: the two features share the runner,
//! the events and the questions, each is told whether the other uses the models, and an event goes to the one
//! that started its run.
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
use std::time::Duration;

use lanterna_core as lc;
use lanterna_core::speech::catalog;
use lanterna_core::subtitles::controller::{
    Abilities, Action, Change, Controller, Input, Media, Notice, Playback, PlayerWork,
    Surroundings, TrackTitle,
};
use lanterna_core::subtitles::driver::{Driver, PlayerJob};
use lanterna_core::transcript::controller as transcript;
use lanterna_core::transcript::controller::Owner;
use lanterna_core::transcript::shell::keep_language;

mod hardware;
mod messages;
mod types;

pub use hardware::*;
pub use types::*;

pub(crate) use messages::message as message_for;

use crate::speech::logic::{self, TranslateAvail};
use crate::speech::platform::MacPlatform;
use crate::speech::{
    self, AskKind, Dirs, Events, Fail, Phase, Question, SpeechEvent, TPhase, TranslateEvent,
};
use crate::transcript::{Panel, Saving, Transcription};
use crate::{Player, Settings, Track};

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) struct State {
    controller: Controller,
    pub(crate) transcript: Transcription,
    driver: Driver<MacPlatform>,
    panel_open: bool,
}

/// What is to be done, in the order it was decided.
#[derive(Default)]
struct Todo {
    actions: VecDeque<Task>,
    /// A thread is carrying one out, and goes on with the rest.
    busy: bool,
}

enum Task {
    Subtitles(Action),
    Transcript(transcript::Action),
    /// The transcript is of another file now.
    AnotherFile,
}

/// Whoever carries out the actions lets the next one do it, also after a panic.
struct Turn<'a>(&'a Mutex<Todo>);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        lock(self.0).busy = false;
    }
}

/// How often a question on screen looks whether the run that asks was stopped.
const WITHDRAW_POLL: Duration = Duration::from_millis(150);

/// A command for the player, with the title of the track it adds.
type Job = (PlayerJob<MacPlatform>, String);

pub(crate) struct Shared {
    pub(crate) player: Arc<lc::Player>,
    pub(crate) host: Arc<dyn SpeechHost>,
    events: Arc<Events>,
    pub(crate) state: Mutex<State>,
    /// The panel of the transcript, while it is open. Locked before `state`, never after.
    pub(crate) panel: Mutex<Option<Panel>>,
    pub(crate) saving: Mutex<Option<Saving>>,
    todo: Mutex<Todo>,
    /// The thread that runs the commands for the player, in order: some take a while.
    jobs: Sender<Job>,
    questions: Arc<Mutex<HashMap<u64, Question>>>,
    next_question: AtomicU64,
}

/// The speech features of one window.
#[derive(uniffi::Object)]
pub struct SpeechController {
    pub(crate) shared: Arc<Shared>,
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
                transcript: Transcription::new(catalog::whisper_runtime().is_some()),
                driver: Driver::new(platform, dirs),
                panel_open: false,
            }),
            panel: Mutex::default(),
            saving: Mutex::default(),
            todo: Mutex::default(),
            jobs,
            questions: Arc::default(),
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
                    quietly(|| shared.on_event(event));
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
        self.queue(actions);
        self.done_with(state);
    }

    /// Tells the transcript `input`, without the surroundings: the playback comes several times a second.
    pub(crate) fn tell_transcript(&self, input: transcript::Input) {
        let mut state = lock(&self.state);
        self.on_transcript(&mut state, input);
        self.done_with(state);
    }

    /// What the user asks of the transcript is judged by the surroundings of now.
    pub(crate) fn ask_transcript(&self, input: transcript::Input) {
        let mut state = lock(&self.state);
        self.surroundings(&mut state);
        self.on_transcript(&mut state, input);
        self.done_with(state);
    }

    /// An event of a run goes to the feature that started it.
    fn on_event(&self, event: SpeechEvent) {
        match transcript::owner(&event) {
            Owner::Subtitles => self.tell(Input::Event(event)),
            Owner::Transcript => self.ask_transcript(transcript::Input::Event(event)),
            Owner::Both => {
                self.tell(Input::Event(event.clone()));
                self.ask_transcript(transcript::Input::Event(event));
            }
        }
    }

    fn on_transcript(&self, state: &mut State, input: transcript::Input) {
        let (another, actions) = state.transcript.on(input);
        if actions
            .iter()
            .any(|a| matches!(a, transcript::Action::KeepTranscriptLanguage(_)))
        {
            // Into the settings at once: the next surroundings must carry it.
            let mut settings = self.host.settings().into_core();
            keep_language(&mut settings, &actions);
            self.host.update_settings(Settings::from(settings));
        }
        let mut todo = lock(&self.todo);
        if another {
            todo.actions.push_back(Task::AnotherFile);
        }
        todo.actions
            .extend(actions.into_iter().map(Task::Transcript));
    }

    /// Queues what the subtitle controller asks for, while it is still locked: the order is kept.
    fn queue(&self, actions: Vec<Action>) {
        let tasks = actions.into_iter().map(Task::Subtitles);
        lock(&self.todo).actions.extend(tasks);
    }

    /// The settings, the panels, the language or the cast changed.
    fn surroundings_changed(&self) {
        let mut state = lock(&self.state);
        self.surroundings(&mut state);
        self.done_with(state);
    }

    fn surroundings(&self, state: &mut State) {
        self.subtitle_surroundings(state);
        self.transcript_surroundings(state);
    }

    fn subtitle_surroundings(&self, state: &mut State) {
        let settings = self.host.settings().into_core();
        let interface = self.host.interface_language();
        state.transcript.reported_busy = state.transcript.controller.busy();
        let around = Surroundings {
            settings: &settings,
            interface: &interface,
            casting: self.host.cast_active(),
            panel_open: state.panel_open,
            models_in_use: state.transcript.reported_busy,
        };
        let actions = state.controller.on(Input::Surroundings(around));
        // Into the queue at once: what follows is decided on top of it.
        self.queue(actions);
    }

    fn transcript_surroundings(&self, state: &mut State) {
        let settings = self.host.settings().into_core();
        let interface = self.host.interface_language();
        state.transcript.reported_deleting = state.controller.deleting();
        let around = transcript::Input::Surroundings {
            settings: &settings,
            interface: &interface,
            casting: self.host.cast_active(),
            models_deleting: state.transcript.reported_deleting,
        };
        self.on_transcript(state, around);
    }

    /// Tells each feature when the other one started or stopped using the models, then carries out what is
    /// queued.
    fn done_with(&self, mut state: MutexGuard<State>) {
        if state.transcript.controller.busy() != state.transcript.reported_busy {
            self.subtitle_surroundings(&mut state);
        }
        if state.controller.deleting() != state.transcript.reported_deleting {
            self.transcript_surroundings(&mut state);
        }
        drop(state);
        loop {
            let task = {
                let mut todo = lock(&self.todo);
                if todo.busy {
                    return;
                }
                let Some(task) = todo.actions.pop_front() else {
                    return;
                };
                todo.busy = true;
                task
            };
            let _turn = Turn(&self.todo);
            match task {
                Task::Subtitles(action) => self.act(action),
                Task::Transcript(action) => self.act_transcript(action),
                Task::AnotherFile => self.host.transcript_changed(true),
            }
        }
    }

    fn ask(&self, question: Question) {
        let id = self.next_question.fetch_add(1, Ordering::SeqCst);
        let (answers, text) = (question.kind.into(), question.text.clone());
        let withdrawn = Arc::clone(question.withdrawn());
        lock(&self.questions).insert(id, question);
        self.host.ask(id, answers, text, None);
        // The run may be stopped while the user reads, as when another file is opened.
        let (host, questions) = (Arc::clone(&self.host), Arc::clone(&self.questions));
        spawn("lanterna-speech-question", move || {
            while lock(&questions).contains_key(&id) {
                if withdrawn.load(Ordering::SeqCst) {
                    lock(&questions).remove(&id);
                    host.ask_withdraw(id);
                    return;
                }
                std::thread::sleep(WITHDRAW_POLL);
            }
        });
    }

    fn keep(&self, change: Change) {
        let mut settings = self.host.settings().into_core();
        change.apply(&mut settings);
        self.host.update_settings(Settings::from(settings));
    }

    fn act_transcript(&self, action: transcript::Action) {
        use transcript::Action as A;
        let caller = lanterna_core::transcript::caller;
        match action {
            A::Recognise(request) => lock(&self.state)
                .driver
                .runner()
                .recognise(request, caller()),
            A::Translate(request) => lock(&self.state)
                .driver
                .runner()
                .translate(request, caller()),
            A::StopRecognition => lock(&self.state).driver.runner().stop_recognition(),
            A::StopTranslation => lock(&self.state).driver.runner().stop_translation(),
            A::LookUp(lookup) => lock(&self.state).driver.runner().look_up(lookup),
            A::LookUpTranslation(lookup) => {
                lock(&self.state)
                    .driver
                    .runner()
                    .look_up_translation(lookup);
            }
            A::ReadCues { request, srt } => {
                lock(&self.state).driver.runner().read_cues(request, srt);
            }
            A::Ask(question) => self.ask(question),
            A::Announce(id) => self
                .host
                .transcript_announce(crate::strings::by_id(id).to_string()),
            // Written when it was decided.
            A::KeepTranscriptLanguage(_) => {}
            A::KeepTurboSpeed(rtf) => self.keep(Change::TurboSpeed(rtf)),
            A::KeepCpuCheck(check) => self.keep(Change::CpuCheck(check)),
            A::ModelsBusy => self.host.message(
                SpeechMessage::DeleteBusy,
                Notice::ModelsBusy.severity().into(),
            ),
            A::Changed => self.host.transcript_changed(false),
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
        self.queue(actions);
        let told = state
            .transcript
            .report(st.path.as_deref(), st.duration, st.audio_track);
        if let Some(input) = told {
            self.on_transcript(&mut state, input);
        }
        // While casting the position is the TV's: `transcript_position` gives it.
        if !self.host.cast_active() {
            let position = st.position;
            self.on_transcript(&mut state, transcript::Input::Playback { position });
        }
        self.done_with(state);
    }

    fn act(&self, action: Action) {
        match action {
            Action::Work(work) => lock(&self.state).driver.work(work),
            Action::Player(work) => self.on_player(work),
            Action::Notice(notice) => self
                .host
                .message(messages::message(notice), notice.severity().into()),
            Action::Save(change) => self.keep(change),
            Action::RefreshSettings => self.host.settings_changed(),
            Action::Ask(question) => self.ask(question),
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
        self.shared
            .tell_transcript(transcript::Input::Opening { file });
    }

    /// The file asked for did not open, and the one before plays on. `loading`: yet another one is on
    /// its way.
    pub fn open_refused(&self, loading: bool) {
        self.shared.tell(Input::OpenRefused { loading });
        self.shared
            .tell_transcript(transcript::Input::OpenRefused { loading });
    }

    /// A file was loaded.
    pub fn loaded(&self, media: SpeechMedia) {
        let file = speech::file_changed();
        let transcribed = self.transcript_media(&media);
        let media = Media {
            local: logic::is_local_file(&media.path),
            path: media.path,
            duration: media.duration,
            speech: media.speech,
            tracks: media.tracks.iter().map(lc_track).collect(),
        };
        let subtitles = Input::Loaded {
            file,
            media,
            loading: false,
        };
        let audio = transcribed.media.transcript;
        let told = transcript::Input::Loaded {
            file,
            media: transcribed.media.clone(),
        };
        let load = |shared: &Shared| {
            let mut state = lock(&shared.state);
            state.transcript.loaded = Some(transcribed);
            state.transcript.files += 1;
            shared.surroundings(&mut state);
            shared.on_transcript(&mut state, told);
            shared.done_with(state);
            // Also when the controller sees nothing new: the panel forgot the lines.
            shared.host.transcript_changed(false);
        };
        // The feature whose runs stop is told first: the other one may then start its own.
        if audio {
            self.shared.tell(subtitles);
            load(&self.shared);
        } else {
            load(&self.shared);
            self.shared.tell(subtitles);
        }
    }

    /// Nothing is loaded any more.
    pub fn closed(&self) {
        let file = speech::file_changed();
        self.shared.tell(Input::Closed { file });
        let mut state = lock(&self.shared.state);
        state.transcript.loaded = None;
        state.transcript.files += 1;
        self.shared
            .on_transcript(&mut state, transcript::Input::Closed { file });
        self.shared.done_with(state);
        self.shared.host.transcript_changed(false);
    }

    /// The track list of the loaded file changed.
    pub fn tracks_changed(&self, tracks: Vec<Track>) {
        let tracks: Vec<lc::Track> = tracks.iter().map(lc_track).collect();
        if let Some(loaded) = lock(&self.shared.state).transcript.loaded.as_mut() {
            loaded.tracks = tracks.clone();
        }
        self.shared.tell(Input::Tracks(&tracks));
        self.shared.playback_changed();
    }

    /// The playback state changed (position, audio track, subtitle track).
    pub fn state_changed(&self) {
        self.shared.playback_changed();
    }

    /// The window is closing: nothing may keep running.
    pub fn shutdown(&self) {
        self.shared.tell_transcript(transcript::Input::Shutdown);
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

    /// A question about the open file waits for its answer.
    pub fn asks(&self) -> bool {
        let state = lock(&self.shared.state);
        state.controller.asks() || state.transcript.controller.asks()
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
pub(crate) mod tests;
