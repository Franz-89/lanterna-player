//! The generated and translated subtitles of one window, as a state machine: what the playback, the
//! user and the worker threads report goes in as an [`Input`], what is to be done comes out as
//! [`Action`]s. It has no lock, no thread and calls nobody, so every application drives the same one
//! from its own main loop, and the order of events can be replayed in a test.
//!
//! The application carries the actions out after it has let go of its own state: the ones that need no
//! window through [`super::driver::Driver`], the rest by itself. It owns the words, the dialogs and the
//! drawing.
//!
//! The rules, by file: this one has the generation (a run belongs to the load of the file it started
//! on, and follows the audio when its subtitles do); `translation.rs` the translation run and what
//! goes on when the generated text grows; `automatic.rs` the offer and the option to translate by
//! itself; `swap.rs` the two tracks in the player.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::catalog::{CpuCheck, ModelChoice, TranslationChoice};
use super::install::Part;
use super::model_policy::Hardware;
use super::run::{
    Fail, Lookup, Outcome, Phase, Question, Source, SpeechEvent, TFail, TPhase, TranslateEvent,
    models_busy,
};
use super::source::{
    TranslateAvail, audio_stream_index, follows_audio, generated_source, has_audio, shows_cached,
    translate_avail, translation_target,
};
use crate::settings::{Settings, SubtitleMode};
use crate::{Track, TrackKind};
use automatic::Automatic;
use swap::{Swap, SwapFiles};
use translation::{Follow, Translation};

mod automatic;
mod swap;
mod translation;

/// The loaded file.
#[derive(Debug, Clone, PartialEq)]
pub struct Media {
    pub path: String,
    pub duration: f64,
    /// A file on a disk (how that is spelled depends on the system).
    pub local: bool,
    /// Its kind of media has speech worth recognizing (`MediaProfile::speech`).
    pub speech: bool,
    pub tracks: Vec<Track>,
}

/// The part of the playback state the subtitles depend on.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Playback<'a> {
    pub path: Option<&'a str>,
    pub audio: Option<i64>,
    pub subtitle: Option<i64>,
    pub position: f64,
}

/// What surrounds the subtitles. The application reports it before any other input that is not the
/// playback; nothing is copied while it stays the same.
#[derive(Debug, Clone, Copy)]
pub struct Surroundings<'a> {
    pub settings: &'a Settings,
    /// The language code of the interface.
    pub interface: &'a str,
    /// A TV plays the file.
    pub casting: bool,
    /// A panel or a dialog is open that no question should cover.
    pub panel_open: bool,
}

/// What happened.
#[derive(Debug)]
pub enum Input<'a> {
    Surroundings(Surroundings<'a>),
    /// A file was asked for. `file` is the new number of the load (see `events::file_changed`), and
    /// belongs to whatever is reported next.
    Opening {
        file: u64,
    },
    /// The file asked for could not be opened and the one before, if any, plays on. `loading`: yet
    /// another one is on its way.
    OpenRefused {
        loading: bool,
    },
    Loaded {
        file: u64,
        media: Media,
        loading: bool,
    },
    /// Nothing is loaded any more.
    Closed {
        file: u64,
    },
    Tracks(&'a [Track]),
    /// The playback changed. It comes several times a second, mostly with another position only.
    Playback(Playback<'a>),
    /// "Generate subtitles" or "Stop".
    ToggleGeneration,
    /// "Translate" or "Stop translating".
    ToggleTranslation,
    /// Whatever runs ends, without a word (a cast begins).
    StopAll,
    /// The user picks a subtitle, or none. Reported before the player does it.
    UserChoseSubtitle,
    /// The option of the automatic translation was turned on or off by the user.
    AutomaticOption(bool),
    /// The processor is to be measured again.
    CheckProcessor,
    /// The settings show the hardware.
    HardwareWanted,
    /// The Delete button of the models.
    DeleteModels,
    /// Something a thread or a dialog of the feature says.
    Event(SpeechEvent),
    /// The window closes: from now on nothing is done any more.
    Shutdown,
}

/// What is to be done, in this order.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Work without a window: [`super::driver::Driver::work`].
    Work(Work),
    /// A command for the player's queue: [`super::driver::Driver::job`].
    Player(PlayerWork),
    Notice(Notice),
    /// A setting changed: keep it.
    Save(Change),
    /// The rows of the settings show something new.
    RefreshSettings,
    /// A thread asks; the answer goes to the question itself.
    Ask(Question),
    /// The offer to translate the subtitles shown, from `source` into `target` (language codes). It
    /// is answered with [`TranslateEvent::Answered`].
    AskAutomatic {
        id: u64,
        source: String,
        target: String,
    },
    /// The offer `id` no longer applies: its dialog closes, answered with "no".
    WithdrawQuestion {
        id: u64,
    },
    /// Whether to delete the models; answered with [`SpeechEvent::DeleteAnswer`].
    ConfirmDelete,
    /// The "translating" indicator appears or goes.
    Working(bool),
}

/// Work without a window or a player.
#[derive(Debug, Clone, PartialEq)]
pub enum Work {
    Generate(GenerationRequest),
    Translate(TranslationRequest),
    StopGeneration,
    StopTranslation,
    /// Stops what still runs, waits for the servers and deletes the models.
    DeleteModels,
    /// Looks for generated subtitles from before; answered with [`SpeechEvent::Cached`].
    LookUp(Lookup),
    /// Looks for a saved translation; answered with [`TranslateEvent::Cached`].
    LookUpTranslation(TranslationLookup),
    /// Answered with [`TranslateEvent::Hardware`].
    ReadHardware,
    /// Answered with [`TranslateEvent::Local`].
    ProbeEngine {
        request: u64,
        choice: TranslationChoice,
        verdicts: Verdicts,
    },
}

/// The processor checks known: the one in the settings, and the one of this session when a debug
/// override keeps the saved one out of play.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Verdicts {
    pub saved: Option<CpuCheck>,
    pub session: Option<CpuCheck>,
}

/// A generation to start.
#[derive(Debug, Clone, PartialEq)]
pub struct GenerationRequest {
    pub session: u64,
    pub media: PathBuf,
    pub duration: f64,
    pub audio_index: u32,
    pub choice: ModelChoice,
    pub turbo_rtf: Option<f64>,
    pub language: Option<String>,
    pub save_next_to_video: bool,
}

/// A translation to start.
#[derive(Debug, Clone, PartialEq)]
pub struct TranslationRequest {
    pub session: u64,
    pub silent: bool,
    pub setup_only: bool,
    pub force_calibration: bool,
    pub choice: TranslationChoice,
    pub verdicts: Verdicts,
    pub media: PathBuf,
    pub duration: f64,
    pub source: Source,
    pub source_tag: String,
    pub target: String,
    pub target_name: String,
    pub save_next_to_video: bool,
}

/// A saved translation to look for.
#[derive(Debug, Clone, PartialEq)]
pub struct TranslationLookup {
    pub request: u64,
    pub path: String,
    pub duration: f64,
    pub target: String,
    pub source_tag: String,
}

/// A command for the player. It does nothing once another file is asked for than the load `file`.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerWork {
    /// Answered with `TrackAdded`.
    Swap {
        file: u64,
        title: TrackTitle,
        remove: Option<PathBuf>,
        add: PathBuf,
        select: bool,
        /// When the user chose a subtitle before this runs, nothing is selected.
        unless: Option<UserChose>,
    },
    /// Which stream the subtitle `track` is, for the run `session`; answered with
    /// [`TranslateEvent::Source`].
    FindSource {
        file: u64,
        session: u64,
        track: i64,
    },
    /// The same for a lookup, which follows at once; `lookup.source_tag` is still empty.
    FindSaved {
        file: u64,
        track: i64,
        lookup: TranslationLookup,
    },
    ShowSubtitles(bool),
}

impl PlayerWork {
    /// The title of the track it adds, for the application to word.
    pub fn title(&self) -> Option<&TrackTitle> {
        match self {
            PlayerWork::Swap { title, .. } => Some(title),
            _ => None,
        }
    }
}

/// Whether the user took the subtitles of a file load into their own hands. Shared with the commands on
/// the player's queue: they may run long after they were asked for.
#[derive(Debug, Clone, Default)]
pub struct UserChose(Arc<AtomicBool>);

impl UserChose {
    fn set(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn get(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

impl PartialEq for UserChose {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The title of a track the feature adds: `Generated (Italian)`, `Italian (translated)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackTitle {
    /// The language of the speech, when it is known.
    Generated(Option<String>),
    Translated(String),
}

/// A message for the viewer; the application words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    GenerationStarting,
    GenerationDone,
    GenerationStopped,
    GenerationFailed(Fail),
    DownloadCancelled,
    Downloading(Part, u8),
    TranslationStarting,
    TranslationDone,
    TranslationStopped,
    TranslationFailed(TFail),
    TranslationDownloading(u8),
    ModelsDeleted,
    DeleteFailed,
    /// The models are in use, or being deleted.
    ModelsBusy,
}

/// How a notice is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

impl Notice {
    pub fn severity(self) -> Severity {
        match self {
            Notice::GenerationFailed(_) | Notice::TranslationFailed(_) | Notice::DeleteFailed => {
                Severity::Error
            }
            Notice::ModelsBusy => Severity::Warning,
            _ => Severity::Info,
        }
    }
}

/// A setting the feature changes by itself.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    TranslateAuto(bool),
    TranslateNeverAsk,
    TurboSpeed(f64),
    CpuCheck(CpuCheck),
}

impl Change {
    pub fn apply(self, settings: &mut Settings) {
        match self {
            Change::TranslateAuto(on) => settings.translate_auto = on,
            Change::TranslateNeverAsk => settings.translate_never_ask = true,
            Change::TurboSpeed(rtf) => settings.speech_turbo_rtf = Some(rtf),
            Change::CpuCheck(check) => settings.translation_cpu_check = Some(check),
        }
    }
}

/// What this computer and this start of the application can do.
#[derive(Debug, Clone, Copy)]
pub struct Abilities {
    /// There is a recognition engine for this system.
    pub recognition: bool,
    /// The application only measures itself: nothing is looked up or offered.
    pub measuring: bool,
}

/// Where a subtitle comes from. It survives the selection of a partly translated track.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Shown {
    /// A track of the player.
    Track(i64),
    /// The generated text of this cache entry.
    Generated(String),
}

/// What the generated track is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Generated {
    /// The language heard. Each audio track (and each fixed language) has an entry of its own, so an
    /// entry not detected yet has none.
    language: Option<String>,
    stream: u32,
}

/// What the translated track is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Translated {
    target: String,
    original: Shown,
}

/// A generation in progress.
#[derive(Debug)]
struct Generation {
    session: u64,
    audio_index: u32,
    phase: Phase,
    percent: u8,
}

/// The deletion of the models.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Deleting {
    No,
    Asking,
    Running,
}

/// The playback, kept to see what changed.
#[derive(Debug, Default)]
struct Now {
    path: Option<String>,
    audio: Option<i64>,
    subtitle: Option<i64>,
    position: f64,
    /// It was reported since the file was loaded: before that it may still be the one of the file
    /// before, also when both have the same path.
    fresh: bool,
    /// The user picked a subtitle the player has not reported yet: what is known is the one left.
    choosing: bool,
}

pub struct Controller {
    abilities: Abilities,
    settings: Settings,
    interface: String,
    casting: bool,
    panel_open: bool,
    shutting_down: bool,
    /// The number of the file load that is current.
    file: u64,
    /// A file is being opened: no track is added and nothing begins by itself.
    loading: bool,
    media: Option<Media>,
    now: Now,
    next_session: u64,
    generation: Option<Generation>,
    generated: Swap<Generated>,
    /// The audio track last looked at, once the track list knows it.
    audio_seen: Option<i64>,
    /// The audio stream of the file last played: a change to another one is the viewer switching
    /// audio (an external audio file in between does not count).
    stream: Option<u32>,
    /// Generated subtitles from before are to be looked for once the audio is known.
    look_up: bool,
    /// The lookup under way: the audio stream and the spoken language it was made for.
    looking_up: Option<(u32, Option<String>)>,
    deleting: Deleting,
    translation: Option<Translation>,
    translated: Swap<Translated>,
    follow: Option<Follow>,
    auto: Automatic,
    hardware: Option<Arc<Hardware>>,
    hardware_definitive: bool,
    hardware_reading: bool,
    session_check: Option<CpuCheck>,
    working: bool,
}

type Actions = Vec<Action>;

impl Controller {
    pub fn new(abilities: Abilities) -> Controller {
        Controller {
            abilities,
            settings: Settings::default(),
            interface: String::new(),
            casting: false,
            panel_open: false,
            shutting_down: false,
            file: 0,
            loading: false,
            media: None,
            now: Now::default(),
            next_session: 1,
            generation: None,
            generated: Swap::default(),
            audio_seen: None,
            stream: None,
            look_up: false,
            looking_up: None,
            deleting: Deleting::No,
            translation: None,
            translated: Swap::default(),
            follow: None,
            auto: Automatic::default(),
            hardware: None,
            hardware_definitive: false,
            hardware_reading: false,
            session_check: None,
            working: false,
        }
    }

    /// Takes in what happened and says what to do about it.
    pub fn on(&mut self, input: Input) -> Vec<Action> {
        let mut actions = Vec::new();
        if self.shutting_down {
            return actions;
        }
        let a = &mut actions;
        match input {
            Input::Playback(playback) => {
                self.now.position = playback.position;
                if !self.notices(&playback) {
                    self.sync_working(a);
                    return actions;
                }
                self.now.fresh = true;
                self.now.choosing = false;
                self.now.path = playback.path.map(str::to_string);
                self.now.audio = playback.audio;
                self.now.subtitle = playback.subtitle;
            }
            Input::Surroundings(around) => {
                if !self.take_in(&around) {
                    return actions;
                }
                if self.casting {
                    self.stop_all(a);
                }
            }
            Input::Opening { file } => self.opening(file, a),
            Input::OpenRefused { loading } => self.open_refused(loading, a),
            Input::Loaded {
                file,
                media,
                loading,
            } => self.loaded(file, Some(media), loading, a),
            Input::Closed { file } => self.loaded(file, None, false, a),
            Input::Tracks(tracks) => {
                if let Some(media) = self.media.as_mut() {
                    media.tracks = tracks.to_vec();
                }
            }
            Input::ToggleGeneration => {
                if self.generation.is_some() {
                    self.stop_generation(true, a);
                } else {
                    self.start_generation(a);
                }
            }
            Input::ToggleTranslation => self.toggle_translation(a),
            Input::StopAll => self.stop_all(a),
            Input::UserChoseSubtitle => self.user_chose_subtitle(a),
            Input::AutomaticOption(on) => self.automatic_option(on, a),
            Input::CheckProcessor => self.check_processor(a),
            Input::HardwareWanted => self.read_hardware(a),
            Input::DeleteModels => self.ask_to_delete(a),
            Input::Event(event) => {
                if self.event(event, a) == Told::Progress {
                    self.sync_working(a);
                    return actions;
                }
            }
            Input::Shutdown => {
                self.withdraw_question(false, a);
                self.auto.opt_in_ends();
                self.stop_all(a);
                self.shutting_down = true;
                return actions;
            }
        }
        // Whatever changed may be what one of these waited for.
        self.follow_audio(a);
        self.look_up_generated(a);
        self.check(a);
        self.sync_working(a);
        actions
    }

    /// Whether this report says more than another position. An application whose surroundings are not
    /// at hand need not ask for them otherwise.
    pub fn notices(&self, playback: &Playback) -> bool {
        !self.now.fresh
            || self.now.choosing
            || self.now.path.as_deref() != playback.path
            || self.now.audio != playback.audio
            || self.now.subtitle != playback.subtitle
    }

    /// Keeps the surroundings; false when they are the ones known.
    fn take_in(&mut self, around: &Surroundings) -> bool {
        let settings = around.settings;
        let same = self.interface == around.interface
            && self.casting == around.casting
            && self.panel_open == around.panel_open
            && self.settings == *settings;
        if same {
            return false;
        }
        let model = self.settings.translation_choice != settings.translation_choice;
        let mode = self.settings.subtitle_mode != settings.subtitle_mode;
        self.settings = settings.clone();
        self.interface = around.interface.to_string();
        self.casting = around.casting;
        self.panel_open = around.panel_open;
        if model {
            self.auto.engine.refresh();
        }
        if mode {
            self.auto.look_again();
        }
        true
    }

    /// Keeps a setting, unless it is so already (the application saved what the user switched).
    fn save(&mut self, change: Change, a: &mut Actions) {
        let before = self.settings.clone();
        change.clone().apply(&mut self.settings);
        if self.settings != before {
            a.push(Action::Save(change));
        }
    }

    // ----- the file

    fn opening(&mut self, file: u64, a: &mut Actions) {
        self.file = file;
        self.loading = true;
        self.withdraw_question(false, a);
        self.show_original(a);
        // The answers under way are for the load before and will not count.
        self.generated.interrupt();
        self.translated.interrupt();
        self.look_up |= self.looking_up.take().is_some();
        if self
            .translation
            .as_ref()
            .is_some_and(|t| t.waits_for_source())
        {
            self.end_translation(false, a);
        }
        self.auto.look_again();
    }

    /// The request is over and the file that was playing goes on: so does whatever ran for it.
    fn open_refused(&mut self, loading: bool, a: &mut Actions) {
        self.loading = loading;
        if loading {
            return;
        }
        if let Some(files) = self.generated.resume() {
            self.swap_generated(files, a);
        }
        if let Some(files) = self.translated.resume() {
            self.swap_translated(files, a);
        }
    }

    /// Another load, of another file or of the same one, or of none. A run belongs to the load it
    /// started on, and a file that was just loaded has none of the tracks that were added before.
    fn loaded(&mut self, file: u64, media: Option<Media>, loading: bool, a: &mut Actions) {
        self.file = file;
        self.loading = loading;
        self.withdraw_question(false, a);
        self.show_original(a);
        self.stop_generation(false, a);
        let follow = self.follow.take();
        self.end_translation(false, a);
        self.follow = follow.filter(|f| f.goes_on_with(media.as_ref().map(|m| m.path.as_str())));
        self.generated = Swap::default();
        self.translated = Swap::default();
        // The first audio track of a load is not a switch.
        self.now.fresh = false;
        self.audio_seen = None;
        self.stream = None;
        self.looking_up = None;
        self.look_up = !self.abilities.measuring
            && media
                .as_ref()
                .is_some_and(|m| m.local && m.speech && has_audio(&m.tracks));
        self.auto
            .file_loaded(media.as_ref().map(|m| m.path.as_str()));
        self.media = media;
    }

    /// What the player holds is the loaded file, and no other is on its way.
    fn playing_here(&self) -> bool {
        !self.loading
            && self.now.fresh
            && self
                .media
                .as_ref()
                .is_some_and(|m| self.now.path.as_deref() == Some(m.path.as_str()))
    }

    // ----- the generation

    /// The own audio stream of the file that plays.
    fn playing_stream(&self) -> Option<u32> {
        audio_stream_index(&self.media.as_ref()?.tracks, self.now.audio)
    }

    /// Subtitles can be generated: a local video with an audio stream of its own that plays here.
    pub fn can_generate(&self) -> bool {
        self.abilities.recognition
            && !self.loading
            && !self.casting
            && self
                .media
                .as_ref()
                .is_some_and(|m| m.speech && m.local && m.duration > 0.0)
            && self.playing_stream().is_some()
    }

    fn start_generation(&mut self, a: &mut Actions) {
        let (true, Some(audio_index), Some(media)) =
            (self.can_generate(), self.playing_stream(), &self.media)
        else {
            return;
        };
        if self.deleting != Deleting::No {
            a.push(Action::Notice(Notice::ModelsBusy));
            return;
        }
        let session = self.next_session;
        self.next_session += 1;
        a.push(Action::Work(Work::Generate(GenerationRequest {
            session,
            media: PathBuf::from(&media.path),
            duration: media.duration,
            audio_index,
            choice: self.settings.speech_model,
            turbo_rtf: self.settings.speech_turbo_rtf,
            language: self.settings.speech_language.clone(),
            save_next_to_video: self.settings.save_subtitles_next_to_video,
        })));
        a.push(Action::Notice(Notice::GenerationStarting));
        self.generation = Some(Generation {
            session,
            audio_index,
            phase: Phase::Preparing,
            percent: 0,
        });
    }

    /// Ends the generation. `told`: the user stopped it and is told so.
    fn stop_generation(&mut self, told: bool, a: &mut Actions) {
        let Some(run) = self.generation.take() else {
            return;
        };
        a.push(Action::Work(Work::StopGeneration));
        if told {
            a.push(Action::Notice(match run.phase {
                Phase::Downloading(_) => Notice::DownloadCancelled,
                _ => Notice::GenerationStopped,
            }));
        }
    }

    fn stop_all(&mut self, a: &mut Actions) {
        self.stop_generation(false, a);
        self.follow = None;
        self.end_translation(false, a);
    }

    /// The viewer switched to another audio stream. Generated subtitles that say what the audio said
    /// move to the new audio: the run starts again on it, and what is saved for it shows at once, also
    /// while the run gets its engine and model ready. Any other subtitles stay, and so does the run
    /// that makes them: nothing is stopped.
    fn follow_audio(&mut self, a: &mut Actions) {
        let (Some(aid), Some(media)) = (self.now.audio, &self.media) else {
            return;
        };
        let known = |t: &Track| t.id == aid && t.kind == TrackKind::Audio;
        if !self.playing_here() || self.audio_seen == Some(aid) || !media.tracks.iter().any(known) {
            return;
        }
        self.audio_seen = Some(aid);
        // An external audio file has no stream of the file: the last one stays the one left.
        let Some(now) = audio_stream_index(&media.tracks, Some(aid)) else {
            return;
        };
        let Some(left) = self.stream.replace(now).filter(|left| *left != now) else {
            return;
        };
        let left_language = media
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio && !t.external)
            .nth(left as usize)
            .and_then(|t| t.lang.as_deref());
        // A run that already moved to another stream (a quick second switch) feeds the generated track
        // shown: the subtitles are those of its stream, whatever is on screen until its first text.
        let running = self.generation.as_ref().map(|r| r.audio_index);
        let shown = self.generated.entry();
        let (stream, language) = generated_source(
            running,
            shown.map(|e| e.stream),
            shown.and_then(|e| e.language.as_deref()),
        );
        let follows = follows_audio(
            self.generated.is(self.now.subtitle),
            stream,
            language.as_deref(),
            left,
            left_language,
        );
        if !follows || running == Some(now) || !self.can_generate() {
            return;
        }
        log::info!("speech: the generated subtitles follow the audio from stream {left} to {now}");
        self.stop_generation(false, a);
        self.look_up = true;
        self.start_generation(a);
    }

    /// Looks for generated subtitles from before, once the playback is that of the loaded file and its
    /// audio stream is known.
    fn look_up_generated(&mut self, a: &mut Actions) {
        let (true, true, Some(media)) = (self.look_up, self.playing_here(), &self.media) else {
            return;
        };
        let Some(audio_index) = self.playing_stream() else {
            return;
        };
        a.push(Action::Work(Work::LookUp(Lookup {
            path: media.path.clone(),
            file: self.file,
            audio_index,
            spoken: self.settings.speech_language.clone(),
        })));
        self.look_up = false;
        self.looking_up = Some((audio_index, self.settings.speech_language.clone()));
    }

    fn show_generated(&mut self, srt: PathBuf, entry: Generated, select: bool, a: &mut Actions) {
        if let Some(files) = self.generated.show(srt, entry, select, self.loading) {
            self.swap_generated(files, a);
        }
    }

    fn swap_generated(&self, files: SwapFiles, a: &mut Actions) {
        let language = self.generated.latest().and_then(|e| e.language.clone());
        a.push(self.swap(TrackTitle::Generated(language), files, None));
    }

    fn swap(&self, title: TrackTitle, files: SwapFiles, unless: Option<UserChose>) -> Action {
        Action::Player(PlayerWork::Swap {
            file: self.file,
            title,
            remove: files.remove,
            add: files.add,
            select: files.select,
            unless,
        })
    }

    // ----- the models

    fn ask_to_delete(&mut self, a: &mut Actions) {
        if self.models_busy() {
            a.push(Action::Notice(Notice::ModelsBusy));
        } else if self.deleting == Deleting::No {
            self.deleting = Deleting::Asking;
            a.push(Action::ConfirmDelete);
        }
    }

    fn models_busy(&self) -> bool {
        models_busy(
            self.generation.as_ref().map(|r| r.phase),
            self.translation.as_ref().map(|t| t.phase),
        )
    }

    /// The user answered. Only now do the runs stop, the ones that only wait (for the playback, for
    /// the text): one that began to work while the question was open keeps its models.
    fn delete_answered(&mut self, yes: bool, a: &mut Actions) {
        if self.deleting != Deleting::Asking {
            return;
        }
        if !yes || self.models_busy() {
            self.deleting = Deleting::No;
            if yes {
                a.push(Action::Notice(Notice::ModelsBusy));
            }
            return;
        }
        self.deleting = Deleting::Running;
        // First: it stops the runs itself, and waits for their servers to let go of the files.
        a.push(Action::Work(Work::DeleteModels));
        self.stop_all(a);
    }

    // ----- what the threads say

    fn event(&mut self, event: SpeechEvent, a: &mut Actions) -> Told {
        let current = self.generation.as_ref().map(|r| r.session);
        match event {
            SpeechEvent::Translate(event) => return self.translate_event(event, a),
            SpeechEvent::Ask { session, question } => {
                let current = match question.translation {
                    true => self.translation.as_ref().map(|t| t.session),
                    false => current,
                };
                // A question that is dropped is answered with "no".
                if current == Some(session) {
                    a.push(Action::Ask(question));
                }
            }
            SpeechEvent::DeleteAnswer(yes) => self.delete_answered(yes, a),
            SpeechEvent::ModelsDeleted(result) => {
                self.deleting = Deleting::No;
                self.auto.engine.refresh();
                a.extend(result.map(|done| {
                    Action::Notice(match done {
                        true => Notice::ModelsDeleted,
                        false => Notice::DeleteFailed,
                    })
                }));
                a.push(Action::RefreshSettings);
            }
            // A late answer for an earlier load (of another file, or of this one before a reload).
            SpeechEvent::Cached { file, .. } | SpeechEvent::TrackAdded { file, .. }
                if file != self.file => {}
            SpeechEvent::Cached {
                srt,
                language,
                audio_index,
                spoken,
                ..
            } => {
                // One that a newer lookup overtook says nothing.
                let Some((_, spoken)) = self
                    .looking_up
                    .take_if(|(asked, by)| *asked == audio_index && *by == spoken)
                else {
                    return Told::Change;
                };
                if self.playing_stream() != Some(audio_index)
                    || self.settings.speech_language != spoken
                {
                    // The audio or the spoken language changed while the lookup ran: look again.
                    self.look_up = true;
                } else if let Some(srt) = srt
                    && shows_cached(
                        self.generation.as_ref().map(|r| r.audio_index),
                        self.generated.entry().map(|e| e.stream),
                        audio_index,
                    )
                {
                    // Shown when nothing generates, or when the run that moved to this audio has not
                    // shown its text yet.
                    let select = self.now.subtitle.is_none()
                        && self.settings.subtitle_mode != SubtitleMode::Off;
                    let stream = audio_index;
                    self.show_generated(srt, Generated { language, stream }, select, a);
                }
            }
            SpeechEvent::TrackAdded { id, .. } => {
                if let Some(files) = self.generated.answered(id) {
                    self.swap_generated(files, a);
                }
            }
            SpeechEvent::Phase { session, .. }
            | SpeechEvent::Progress { session, .. }
            | SpeechEvent::Track { session, .. }
            | SpeechEvent::Measured { session, .. }
            | SpeechEvent::Finished { session, .. }
                if current != Some(session) => {}
            SpeechEvent::Phase { phase, .. } => self.generation_phase(phase, a),
            SpeechEvent::Progress { percent, .. } => {
                if let Some(run) = self.generation.as_mut() {
                    run.percent = percent;
                    if let Phase::Downloading(part) = run.phase {
                        a.push(Action::Notice(Notice::Downloading(part, percent)));
                    }
                }
                return Told::Progress;
            }
            SpeechEvent::Track { srt, language, .. } => {
                if let Some(stream) = self.generation.as_ref().map(|r| r.audio_index) {
                    self.show_generated(srt, Generated { language, stream }, true, a);
                    self.text_grew(a);
                }
            }
            SpeechEvent::Measured { rtf, .. } => {
                log::info!("speech: the turbo model runs at {rtf:.1}x real time");
                self.save(Change::TurboSpeed((rtf * 10.0).round() / 10.0), a);
            }
            SpeechEvent::Finished { outcome, .. } => {
                self.generation = None;
                match outcome {
                    Outcome::Complete => a.push(Action::Notice(Notice::GenerationDone)),
                    Outcome::Failed(fail) => {
                        a.push(Action::Notice(Notice::GenerationFailed(fail)));
                    }
                    Outcome::Cancelled | Outcome::Declined => {}
                }
            }
        }
        Told::Change
    }

    fn generation_phase(&mut self, phase: Phase, a: &mut Actions) {
        let Some(run) = self.generation.as_mut() else {
            return;
        };
        let was_generating = matches!(run.phase, Phase::Generating | Phase::Waiting);
        let begins = phase == Phase::Generating && !was_generating;
        run.phase = phase;
        // The percent of a download that is over is not the one of the text.
        if matches!(phase, Phase::Preparing | Phase::Downloading(_))
            || (begins && run.percent == 100)
        {
            run.percent = 0;
        }
        if begins {
            a.push(Action::Notice(Notice::GenerationStarting));
        }
    }

    // ----- what the window shows

    /// The generation in progress: its phase and percent.
    pub fn generation(&self) -> Option<(Phase, u8)> {
        self.generation.as_ref().map(|r| (r.phase, r.percent))
    }

    /// The translation in progress: its phase and percent.
    pub fn translation(&self) -> Option<(TPhase, u8)> {
        self.translation.as_ref().map(|t| (t.phase, t.percent))
    }

    /// The processor is being measured.
    pub fn calibrating(&self) -> bool {
        self.translation.as_ref().is_some_and(|t| t.calibrating)
    }

    /// The language subtitles are translated into.
    pub fn target(&self) -> String {
        translation_target(&self.settings.subtitle_languages, &self.interface)
    }

    /// Whether the subtitle shown can be translated.
    pub fn translate_avail(&self) -> TranslateAvail {
        if self.casting || self.media.is_none() {
            return TranslateAvail::NoSubtitle;
        }
        let selected = self.selected_subtitle();
        let spoken = selected.and_then(|t| self.subtitle_language(t));
        translate_avail(selected, spoken, &self.target())
    }

    /// The track the shown translation was made from, when the player still lists it.
    pub fn translation_original(&self) -> Option<i64> {
        if !self.translated.is(self.now.subtitle) {
            return None;
        }
        match &self.translated.entry()?.original {
            Shown::Track(id) => Some(*id),
            Shown::Generated(key) => (self.generated_key().as_ref() == Some(key))
                .then(|| self.generated.id())
                .flatten(),
        }
    }

    /// An automatic translation is on and what is being watched is not translated yet.
    pub fn working(&self) -> bool {
        self.working
    }

    /// The hardware, once it was read; provisional while the card cannot be listed.
    pub fn hardware(&self) -> Option<&Arc<Hardware>> {
        self.hardware.as_ref()
    }

    /// The processor check measured under a debug override: it counts for this session only.
    pub fn session_check(&self) -> Option<&CpuCheck> {
        self.session_check.as_ref()
    }

    /// The processor checks known.
    fn verdicts(&self) -> Verdicts {
        Verdicts {
            saved: self.settings.translation_cpu_check.clone(),
            session: self.session_check.clone(),
        }
    }

    // ----- the subtitle shown

    fn selected_subtitle(&self) -> Option<&Track> {
        let id = self.now.subtitle?;
        let tracks = &self.media.as_ref()?.tracks;
        tracks
            .iter()
            .find(|t| t.kind == TrackKind::Subtitle && t.id == id)
    }

    /// The language of a subtitle track: the one heard for the generated one, the target for the
    /// translated one, the tag of the file for the others.
    fn subtitle_language<'a>(&'a self, track: &'a Track) -> Option<&'a str> {
        if self.generated.is(Some(track.id)) {
            self.generated.entry()?.language.as_deref()
        } else if self.translated.is(Some(track.id)) {
            Some(self.translated.entry()?.target.as_str())
        } else {
            track.lang.as_deref()
        }
    }

    /// The cache entry of the generated track: its file name without the extension. The entry the
    /// player shows, not one still on its way in.
    fn generated_key(&self) -> Option<String> {
        let stem = self.generated.file()?.file_stem()?;
        Some(stem.to_string_lossy().into_owned())
    }

    /// The subtitles shown, as a translation reads them.
    fn shown(&self) -> Option<Shown> {
        if self.generated.is(self.now.subtitle) {
            self.generated_key().map(Shown::Generated)
        } else {
            self.now.subtitle.map(Shown::Track)
        }
    }
}

/// What an event changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    /// Only how far a run is.
    Progress,
    Change,
}

#[cfg(test)]
mod tests;
