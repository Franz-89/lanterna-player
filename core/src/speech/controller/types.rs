//! What goes into the controller and what comes out of it.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::Track;
use crate::settings::Settings;
use crate::speech::catalog::{CpuCheck, ModelChoice, TranslationChoice};
use crate::speech::install::Part;
use crate::speech::run::{Fail, Lookup, Question, Source, SpeechEvent, TFail};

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
    /// The option of the automatic translation was turned on or off by the user. Reported before the
    /// surroundings with the changed setting: a run that starts first is not one of the opt-in, and
    /// stopping it would leave the option on.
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
        remove: Vec<PathBuf>,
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
        path: String,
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
    pub(super) fn set(&self) {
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
