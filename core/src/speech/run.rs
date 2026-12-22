//! The vocabulary of the speech runs, one for every application: the phases a run goes through, how
//! it ends and why it fails, the events its thread sends to the window, the question it may ask and
//! the handle that stops it. The runs themselves are in [`super::worker`] (generation) and
//! [`super::translate_worker`] (translation).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::auto_translate::Local;
use super::catalog::{CpuCheck, TranslationModel};
use super::events::{EventQueue, ReplySender};
use super::generation::{GenerationEvent, GenerationFailure, GenerationOutcome, GenerationPhase};
use super::install::{InstallError, Part};
use super::model_policy::Hardware;
use super::process::{ManagedChild, ServerSlot};
use super::source::TrackSource;
use super::translate::TranslateFail;
use super::translation::{
    TranslationEvent, TranslationFailure, TranslationOutcome, TranslationPhase,
};

/// Where a generation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Choosing the model, asking, starting the server.
    Preparing,
    Downloading(Part),
    Generating,
    /// The part ahead of the playback is done; the run waits for the position to move.
    Waiting,
}

/// Where a translation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TPhase {
    /// Reading the subtitles, asking, checking what is installed.
    Preparing,
    Downloading,
    /// Starting the local model.
    Starting,
    Translating,
    /// Nothing to translate yet: waiting for the playback or for the generated text.
    Waiting,
}

/// Why a generation (or the download of a translation) failed; the application words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fail {
    Network,
    Corrupt,
    Disk,
    Extract,
    /// A component is not pinned in this version, or there is no engine for this system.
    Unavailable,
    /// The recognizer did not start or kept failing.
    Engine,
    /// `ffmpeg` is missing: the audio cannot be read.
    MissingFfmpeg,
    Unknown,
}

/// Why a translation failed; the application words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TFail {
    /// The download of the local model failed.
    Download(Fail),
    /// The local translation engine did not start.
    Engine,
    /// The local translation server answered with an error, or did not answer.
    Service(TranslateFail),
    /// The subtitles cannot be read.
    Source,
    /// `ffmpeg` is missing: an embedded subtitle cannot be read.
    MissingFfmpeg,
    Unknown,
}

/// How a generation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The whole file is covered.
    Complete,
    /// Stopped by the user, or the file changed.
    Cancelled,
    /// The user said no to the download.
    Declined,
    Failed(Fail),
}

/// How a translation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TOutcome {
    Complete,
    /// Everything generated so far is translated and the generation is not running any more: the
    /// translation ends here and is started again when more text comes.
    UpTo,
    Cancelled,
    /// The user said no to a question, or this computer cannot translate locally.
    Declined,
    /// What the window found ready a moment ago was not (little free memory right now, a component
    /// gone between its check and the start): nothing is wrong with the opt-in and nothing is saved.
    NotReady,
    /// The processor check found the processor too slow for translating as the video plays.
    TooSlow,
    Failed(TFail),
}

impl From<InstallError> for Outcome {
    fn from(e: InstallError) -> Outcome {
        Outcome::Failed(match e {
            InstallError::Cancelled => return Outcome::Cancelled,
            InstallError::Unavailable => Fail::Unavailable,
            InstallError::Network => Fail::Network,
            InstallError::Disk => Fail::Disk,
            InstallError::Corrupt => Fail::Corrupt,
            InstallError::Extract => Fail::Extract,
        })
    }
}

impl From<InstallError> for TOutcome {
    fn from(e: InstallError) -> TOutcome {
        match Outcome::from(e) {
            Outcome::Failed(fail) => TOutcome::Failed(TFail::Download(fail)),
            _ => TOutcome::Cancelled,
        }
    }
}

impl From<GenerationOutcome> for Outcome {
    fn from(outcome: GenerationOutcome) -> Outcome {
        match outcome {
            GenerationOutcome::Complete => Outcome::Complete,
            GenerationOutcome::Cancelled => Outcome::Cancelled,
            GenerationOutcome::Failed(failure) => Outcome::Failed(match failure {
                GenerationFailure::Engine => Fail::Engine,
                GenerationFailure::Disk => Fail::Disk,
                GenerationFailure::Unknown => Fail::Unknown,
            }),
        }
    }
}

impl From<TranslationOutcome> for TOutcome {
    fn from(outcome: TranslationOutcome) -> TOutcome {
        match outcome {
            TranslationOutcome::Complete => TOutcome::Complete,
            TranslationOutcome::UpTo => TOutcome::UpTo,
            TranslationOutcome::Cancelled => TOutcome::Cancelled,
            TranslationOutcome::Failed(failure) => TOutcome::Failed(match failure {
                TranslationFailure::MissingFfmpeg => TFail::MissingFfmpeg,
                TranslationFailure::Source => TFail::Source,
                TranslationFailure::Unknown => TFail::Unknown,
                TranslationFailure::Engine => TFail::Engine,
                TranslationFailure::Service(fail) => TFail::Service(fail),
            }),
        }
    }
}

/// The answers a question offers (the application words them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskKind {
    /// "Download" and "Cancel".
    Download,
    /// "OK" and "Cancel".
    Ok,
    /// "Delete the model" and "Keep it".
    DeleteKeep,
}

/// A yes/no question a worker thread asks the window. The window shows it and calls
/// [`Question::answer`]; a question that is dropped unanswered counts as "no".
#[derive(Clone)]
pub struct Question {
    pub text: String,
    /// The answers the window offers.
    pub kind: AskKind,
    /// Asked by a translation (its session numbers are its own), not by the generation.
    pub translation: bool,
    pub(super) reply: ReplySender,
}

impl Question {
    /// Gives the answer to the thread that waits for it. Only the first answer counts.
    pub fn answer(&self, yes: bool) {
        self.reply.answer(yes);
    }
}

impl std::fmt::Debug for Question {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Question")
            .field("text", &self.text)
            .finish_non_exhaustive()
    }
}

impl PartialEq for Question {
    fn eq(&self, other: &Self) -> bool {
        self.reply.same(&other.reply)
    }
}

/// What the threads of the speech features tell the window, for the generation and (inside
/// [`SpeechEvent::Translate`]) for the translation. `session` identifies a run; events of an old one
/// are ignored.
#[derive(Debug, Clone, PartialEq)]
pub enum SpeechEvent {
    Phase {
        session: u64,
        phase: Phase,
    },
    Progress {
        session: u64,
        percent: u8,
    },
    /// The SRT has (new) lines: add it as a track, or replace it.
    Track {
        session: u64,
        srt: PathBuf,
        language: Option<String>,
    },
    /// Speed of the turbo model on this computer, in times real time.
    Measured {
        session: u64,
        rtf: f64,
    },
    /// The last event of a run. It always comes, whatever ended the run.
    Finished {
        session: u64,
        outcome: Outcome,
    },
    /// The answer of a lookup for generated subtitles from before: `srt` is `None` when there are
    /// none (the answer still comes, so a lookup overtaken by an audio change is made again).
    Cached {
        path: String,
        srt: Option<PathBuf>,
        language: Option<String>,
        /// What the lookup was made for: the file load (see [`super::events::file_session`]), the
        /// audio stream and the spoken language the user had fixed. The answer is used only if they
        /// are still the current ones.
        file: u64,
        audio_index: u32,
        spoken: Option<String>,
    },
    /// The track swap for the SRT of the file at `path` ran, while file load number `file` was
    /// current; `id` is the track it got.
    TrackAdded {
        path: String,
        file: u64,
        id: Option<i64>,
    },
    /// A thread of the run `session` asks the user something (only where the application shows the
    /// question on its own thread, see [`super::platform::Platform::ask`]).
    Ask {
        session: u64,
        question: Question,
    },
    /// The delete dialog closed: `None` the user said no, else whether the models are gone.
    ModelsDeleted(Option<bool>),
    /// The translation reports.
    Translate(TranslateEvent),
}

/// What the threads of the translation tell the window. `session` identifies a run; events of an old
/// one are ignored. `request` numbers a lookup in the same way.
#[derive(Debug, Clone, PartialEq)]
pub enum TranslateEvent {
    Phase {
        session: u64,
        phase: TPhase,
    },
    Progress {
        session: u64,
        percent: u8,
    },
    /// The processor check of `session` begins.
    Calibrating {
        session: u64,
    },
    /// The processor check of `session` is over; `check` is `None` when it was aborted. A verdict
    /// measured under a debug override (`persist` false) is kept for the session only.
    Calibrated {
        session: u64,
        check: Option<CpuCheck>,
        persist: bool,
    },
    /// Translation files changed on disk (a component downloaded, an old or a slow model deleted).
    ModelsChanged,
    /// The stretches of the file the run has translated so far (and those it needs no translation
    /// for): the indicator shows while the position is outside them.
    Covered {
        session: u64,
        ranges: Vec<(f64, f64)>,
    },
    /// The translated SRT has (new) lines: add it as a track, or replace it.
    Track {
        session: u64,
        srt: PathBuf,
    },
    /// The last event of a run. It always comes, whatever ended the run.
    Finished {
        session: u64,
        outcome: TOutcome,
    },
    /// The track swap for the translated SRT of the file at `path` ran, while file load number
    /// `file` was current; `id` is the track it got.
    TrackAdded {
        path: String,
        file: u64,
        id: Option<i64>,
    },
    /// The player says which stream the subtitle to translate is, for the file load `file`.
    Source {
        session: u64,
        file: u64,
        source: Result<(TrackSource, String), String>,
    },
    /// The saved translation of a subtitle was looked up for the automatic translation: `srt` is the
    /// saved track (if there is one), `complete` says whether it covers the whole file.
    Cached {
        request: u64,
        path: String,
        target: String,
        srt: Option<PathBuf>,
        complete: bool,
    },
    /// The player dropped the command that was to resolve the subtitle of lookup `request`.
    LookupAbandoned {
        request: u64,
    },
    /// The hardware has been read. `definitive` is false while the graphics card could not be listed
    /// for a reason that may pass.
    Hardware {
        hardware: Arc<Hardware>,
        definitive: bool,
    },
    /// Whether files of the engine or of `model` are missing (`model` is `None` when this computer
    /// has none to run).
    Readiness {
        request: u64,
        model: Option<TranslationModel>,
        missing: bool,
    },
    /// What is known about the local engine on this computer.
    Local {
        request: u64,
        local: Local,
    },
    /// The question about automatic translation was answered (`yes`, and `never`: the "don't ask
    /// again" box) or taken back by the application (`withdrawn`).
    AutoAnswer {
        path: String,
        yes: bool,
        never: bool,
        withdrawn: bool,
    },
    /// The keys of the retired online services were removed from the system's keyring: the setting
    /// remembers it so that it is not tried again.
    CredentialsCleaned,
}

impl SpeechEvent {
    /// What the generation loop reports, as the event of the run `session`.
    pub(super) fn of_generation(session: u64, event: GenerationEvent) -> SpeechEvent {
        match event {
            GenerationEvent::Phase(phase) => SpeechEvent::Phase {
                session,
                phase: match phase {
                    GenerationPhase::Generating => Phase::Generating,
                    GenerationPhase::Waiting => Phase::Waiting,
                },
            },
            GenerationEvent::Progress(percent) => SpeechEvent::Progress { session, percent },
            GenerationEvent::Track { srt, language } => SpeechEvent::Track {
                session,
                srt,
                language,
            },
            GenerationEvent::Measured(rtf) => SpeechEvent::Measured { session, rtf },
        }
    }
}

impl TranslateEvent {
    /// What the translation loop reports, as the event of the run `session`.
    pub(super) fn of_translation(session: u64, event: TranslationEvent) -> TranslateEvent {
        match event {
            TranslationEvent::Phase(phase) => TranslateEvent::Phase {
                session,
                phase: match phase {
                    TranslationPhase::Translating => TPhase::Translating,
                    TranslationPhase::Waiting => TPhase::Waiting,
                },
            },
            TranslationEvent::Progress(percent) => TranslateEvent::Progress { session, percent },
            TranslationEvent::Covered(ranges) => TranslateEvent::Covered { session, ranges },
            TranslationEvent::Track(srt) => TranslateEvent::Track { session, srt },
        }
    }
}

/// The queue between the speech threads and the window (see [`EventQueue`]).
pub type SpeechEvents = EventQueue<SpeechEvent>;

/// The folders of the feature.
#[derive(Debug, Clone)]
pub struct Dirs {
    pub models: PathBuf,
    pub subtitles: PathBuf,
    /// Where the logs of the servers go.
    pub data: PathBuf,
}

impl Dirs {
    /// The `models` and `subtitles` folders in the application's data folder. `LANTERNA_MODELS_DIR`
    /// moves the models, for tests with a model that is already on the disk.
    pub fn resolve() -> Dirs {
        let models = std::env::var_os("LANTERNA_MODELS_DIR")
            .filter(|d| !d.is_empty())
            .map_or_else(super::default_models_dir, PathBuf::from);
        Dirs {
            models,
            subtitles: super::default_subtitles_dir(),
            data: crate::default_dirs().data_dir,
        }
    }
}

/// The pieces of a run that the window keeps to stop it: the flag its thread looks at and the slot
/// of its server.
pub struct Handle<S: ManagedChild> {
    pub stop: Arc<AtomicBool>,
    pub slot: Arc<ServerSlot<S>>,
}

impl<S: ManagedChild> Clone for Handle<S> {
    fn clone(&self) -> Self {
        Handle {
            stop: Arc::clone(&self.stop),
            slot: Arc::clone(&self.slot),
        }
    }
}

impl<S: ManagedChild> Default for Handle<S> {
    fn default() -> Self {
        Handle::new()
    }
}

impl<S: ManagedChild> Handle<S> {
    pub fn new() -> Handle<S> {
        Handle {
            stop: Arc::new(AtomicBool::new(false)),
            slot: Arc::new(ServerSlot::default()),
        }
    }

    /// Stops the run: the thread ends at its next look at the flag, and the request it is waiting
    /// for fails at once because the server is gone. Never waits: the window's thread calls it.
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.slot.kill();
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
}

/// The models cannot be deleted while work is using them: a download, a recognizer that is starting
/// or recognizing, a translation that is starting or translating. A run that only waits for the
/// playback to move, or for the text to translate, is stopped for the deletion instead.
pub fn models_busy(generating: Option<Phase>, translating: Option<TPhase>) -> bool {
    matches!(
        generating,
        Some(Phase::Preparing | Phase::Downloading(_) | Phase::Generating)
    ) || matches!(
        translating,
        Some(TPhase::Preparing | TPhase::Downloading | TPhase::Starting | TPhase::Translating)
    )
}

/// Runs `work` and gives its result, or `on_panic` when it panicked: the window waits for the end of
/// every run, so a panic must end it like any other failure.
pub(super) fn guarded<T>(what: &str, session: u64, on_panic: T, work: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| {
        log::error!("{what}: run {session} panicked");
        on_panic
    })
}

#[cfg(test)]
mod tests;
