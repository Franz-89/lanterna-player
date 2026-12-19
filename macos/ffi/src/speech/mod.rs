//! Generated subtitles: the worker threads (download, recognition, translation) and the plain data
//! they report to the window. The window side is the Swift `SpeechController`, driven through
//! `speech_api`; everything that needs no process or disk is in [`logic`].

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use lanterna_core::speech::events::{EventQueue, ReplySender, await_reply};

pub mod auto;
pub mod download;
pub mod gpu;
pub mod install;
pub mod keychain;
pub mod logic;
pub mod models;
pub mod procs;
pub mod translate;
pub mod worker;

pub use lanterna_core::speech::events::{file_changed, file_session};

/// What is being downloaded now (for the on-screen message).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Engine,
    Model,
}

/// Where a run is.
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

/// Why a run failed, in the words the user gets.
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

/// How a run ended.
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

/// The answers a question offers (the window words them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskKind {
    /// "Download" and "Cancel".
    Download,
    /// "OK" and "Cancel".
    Ok,
}

/// A yes/no question a worker thread asks the window. The window shows it and calls
/// [`Question::answer`]; a question that is dropped unanswered counts as "no".
#[derive(Clone)]
pub struct Question {
    pub text: String,
    /// The answers the window offers.
    pub kind: AskKind,
    /// An address inside `text` that the window makes clickable.
    pub link: Option<String>,
    /// Asked by a translation (its session numbers are its own), not by the generation.
    pub translation: bool,
    reply: ReplySender,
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

/// What the threads tell the window. `session` identifies a run; events of an old one are ignored.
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
        /// What the lookup was made for: the file load (see [`file_session`]), the audio stream and
        /// the spoken language the user had fixed. The answer is used only if they are still the
        /// current ones.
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
    /// A thread of the run `session` asks the user something.
    Ask {
        session: u64,
        question: Question,
    },
    /// The delete dialog closed: `None` the user said no, else whether the models are gone.
    ModelsDeleted(Option<bool>),
    /// A translation reports.
    Translate(TranslateEvent),
}

/// Why a translation failed, in the words the user gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TFail {
    /// The download of the local model failed.
    Download(Fail),
    /// The local translation engine did not start.
    Engine,
    /// The local translation server answered with an error, or did not answer.
    Service(logic::TranslateFail),
    /// The subtitles cannot be read.
    Source,
    /// `ffmpeg` is missing: an embedded subtitle cannot be read.
    MissingFfmpeg,
    Unknown,
}

/// How a translation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TOutcome {
    Complete,
    /// Everything generated so far is translated and the generation is not running any more: the
    /// translation ends here and is started again when more text comes.
    UpTo,
    Cancelled,
    /// The user said no to a question, or this Mac cannot translate locally.
    Declined,
    Failed(TFail),
}

/// What the translation thread tells the window. `session` identifies a run; events of an old
/// one are ignored.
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
    /// The ranges the translation cache entry covers now.
    Covered {
        session: u64,
        ranges: Vec<(f64, f64)>,
    },
    /// Whether the translation engine's files are missing, found for the numbered readiness request.
    Readiness {
        request: u64,
        missing: bool,
    },
    /// The saved translation for the loaded file was looked up (`srt` is `None` when there is none).
    Cached {
        request: u64,
        path: String,
        target: String,
        srt: Option<PathBuf>,
        complete: bool,
    },
    /// The translated SRT has (new) lines: add it as a track, or replace it.
    Track {
        session: u64,
        srt: PathBuf,
    },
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
    /// The player says which stream the subtitle to translate is.
    Source {
        session: u64,
        /// The file load the answer is for.
        file: u64,
        source: Result<(lanterna_core::speech::source::TrackSource, String), String>,
    },
}

/// The queue between the worker threads and the window (see [`EventQueue`]). The window's module sets the
/// waker; tests read the queue directly.
pub type Events = EventQueue<SpeechEvent>;

/// Asks the window `text` and waits for the answer, giving up (with "no") as soon as `stop` is set
/// or the window drops the question.
pub fn ask_unless_stopped(events: &Events, session: u64, text: String, stop: &AtomicBool) -> bool {
    ask_with(
        events,
        session,
        text,
        (AskKind::Download, None),
        false,
        stop,
    )
}

/// [`ask_unless_stopped`] with the kind of answers and an address inside the text to make
/// clickable (`how`), for a question of a translation or of the generation.
pub fn ask_with(
    events: &Events,
    session: u64,
    text: String,
    how: (AskKind, Option<String>),
    translation: bool,
    stop: &AtomicBool,
) -> bool {
    let (reply, rx) = ReplySender::channel();
    let question = Question {
        text,
        kind: how.0,
        link: how.1,
        translation,
        reply,
    };
    events.push(SpeechEvent::Ask { session, question });
    await_reply(rx, stop)
}

/// The folders of the feature.
#[derive(Debug, Clone)]
pub struct Dirs {
    pub models: PathBuf,
    pub subtitles: PathBuf,
    /// Where the log of the recognizer goes.
    pub data: PathBuf,
}

impl Dirs {
    /// `$XDG_DATA_HOME/Lanterna/models` and `.../subtitles` (inside the app's own data folder in
    /// the Flatpak). `LANTERNA_MODELS_DIR` moves the models, for tests with a model that is
    /// already on the disk.
    pub fn resolve() -> Dirs {
        let models = std::env::var_os("LANTERNA_MODELS_DIR")
            .filter(|d| !d.is_empty())
            .map_or_else(lanterna_core::speech::default_models_dir, PathBuf::from);
        Dirs {
            models,
            subtitles: lanterna_core::speech::default_subtitles_dir(),
            data: lanterna_core::default_dirs().data_dir,
        }
    }
}

#[cfg(test)]
mod tests;
