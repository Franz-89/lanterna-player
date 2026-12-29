//! The vocabulary of the speech runs, one for every application: the phases a run goes through, how
//! it ends and why it fails, the events its thread sends to the window, the question it may ask and
//! the handle that stops it. The runs themselves are in [`super::worker`] (generation) and
//! [`super::translate_worker`] (translation).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::catalog::CpuCheck;
use super::events::{EventQueue, ReplySender};
use super::generation::{GenerationFailure, GenerationOutcome};
use super::install::{InstallError, Part};
use super::model_policy::Hardware;
use super::process::{ManagedChild, ServerSlot};
use super::runner::Local;
use super::source::TrackSource;
use super::srt::Cue;
use super::translate::TranslateFail;
use super::translation::{TranslationFailure, TranslationOutcome};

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
    pub(crate) reply: ReplySender,
    /// Set when the run that asks is stopped.
    pub(crate) stop: Arc<AtomicBool>,
}

impl Question {
    /// Set when the run that asks is stopped, as when another file is opened: the question no longer
    /// applies and the window closes it.
    pub fn withdrawn(&self) -> &Arc<AtomicBool> {
        &self.stop
    }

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
        srt: Option<PathBuf>,
        language: Option<String>,
        /// What the lookup was made for: the file load (see [`super::events::file_session`]), the
        /// audio stream and the spoken language the user had fixed. The answer is used only if they
        /// are still the current ones.
        file: u64,
        audio_index: u32,
        spoken: Option<String>,
        /// How much of the file the entry covers (see [`super::cache::SubtitleCache::percent`]),
        /// and whether it is complete. 0 and false when nothing was saved; a complete entry without
        /// lines (no speech in the file) has no `srt` but is complete and keeps its language.
        percent: u8,
        complete: bool,
    },
    /// The lines of the SRT asked for with `request`; none when the file cannot be read.
    Cues {
        request: u64,
        srt: PathBuf,
        cues: Vec<Cue>,
    },
    /// The swap of the generated track asked for in the file load `file` ran; `id` is the track it got.
    TrackAdded {
        file: u64,
        id: Option<i64>,
    },
    /// A thread of the run `session` asks the user something (only where the application shows the
    /// question on its own thread, see [`super::platform::Platform::ask`]).
    Ask {
        session: u64,
        question: Question,
    },
    /// The question before the models are deleted was answered.
    DeleteAnswer(bool),
    /// The deletion is over: whether the models are gone.
    ModelsDeleted(bool),
    /// The translation reports.
    Translate(TranslateEvent),
}

impl SpeechEvent {
    /// The run the event belongs to, a translation run included; `None` for what answers a lookup, a
    /// player swap or a question of the window.
    pub fn session(&self) -> Option<u64> {
        match self {
            SpeechEvent::Phase { session, .. }
            | SpeechEvent::Progress { session, .. }
            | SpeechEvent::Track { session, .. }
            | SpeechEvent::Measured { session, .. }
            | SpeechEvent::Finished { session, .. }
            | SpeechEvent::Ask { session, .. } => Some(*session),
            SpeechEvent::Translate(event) => event.session(),
            SpeechEvent::Cached { .. }
            | SpeechEvent::Cues { .. }
            | SpeechEvent::TrackAdded { .. }
            | SpeechEvent::DeleteAnswer(_)
            | SpeechEvent::ModelsDeleted(_) => None,
        }
    }
}

impl TranslateEvent {
    fn session(&self) -> Option<u64> {
        match self {
            TranslateEvent::Phase { session, .. }
            | TranslateEvent::Progress { session, .. }
            | TranslateEvent::Calibrating { session }
            | TranslateEvent::Calibrated { session, .. }
            | TranslateEvent::Covered { session, .. }
            | TranslateEvent::Track { session, .. }
            | TranslateEvent::Finished { session, .. }
            | TranslateEvent::Source { session, .. } => Some(*session),
            TranslateEvent::ModelsChanged
            | TranslateEvent::TrackAdded { .. }
            | TranslateEvent::Cached { .. }
            | TranslateEvent::LookupAbandoned { .. }
            | TranslateEvent::Hardware { .. }
            | TranslateEvent::Local { .. }
            | TranslateEvent::Answered { .. }
            | TranslateEvent::CredentialsCleaned => None,
        }
    }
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
    /// The swap of the translated track asked for in the file load `file` ran; `id` is the track it
    /// got.
    TrackAdded {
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
    /// What is known about the local engine on this computer.
    Local {
        request: u64,
        local: Local,
    },
    /// The question `id` about automatic translation was closed: `yes`, and `never` for the "don't ask
    /// again" box. One the application took back is answered too, with "no".
    Answered {
        id: u64,
        yes: bool,
        never: bool,
    },
    /// The keys of the retired online services were removed from the system's keyring: the setting
    /// remembers it so that it is not tried again.
    CredentialsCleaned,
}

/// Where the lines to translate come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The generated subtitles of this cache entry: they grow while the translation follows them.
    Generated { key: String },
    /// A subtitle track, read once.
    Track(TrackSource),
}

/// A lookup for generated subtitles of the file that was just opened.
#[derive(Debug, Clone, PartialEq)]
pub struct Lookup {
    /// The file as the player names it.
    pub path: String,
    /// How long the file is, in seconds; 0 when unknown.
    pub duration: f64,
    /// The number of the file load the lookup is for.
    pub file: u64,
    pub audio_index: u32,
    /// The spoken language the user fixed, if any.
    pub spoken: Option<String>,
    /// The shape of lines looked for, as in the recognition that made them.
    pub variant: Option<&'static str>,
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
            data: crate::common::util::data_dir(),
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

/// The percent kept for a generation means nothing once it goes from `was` to `now`: a download
/// counts its own, and the one of a download is not the one of the text.
pub fn restarts_percent(was: Phase, now: Phase, percent: u8) -> bool {
    let generating = |phase| matches!(phase, Phase::Generating | Phase::Waiting);
    let begins = now == Phase::Generating && !generating(was);
    matches!(now, Phase::Preparing | Phase::Downloading(_)) || (begins && percent == 100)
}

/// The measured speed of the turbo model as it is kept in the settings: one decimal.
pub fn rounded_speed(rtf: f64) -> f64 {
    (rtf * 10.0).round() / 10.0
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
#[cfg(feature = "pinned-download")]
pub(super) fn guarded<T>(what: &str, session: u64, on_panic: T, work: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| {
        log::error!("{what}: run {session} panicked");
        on_panic
    })
}

#[cfg(test)]
mod tests;
