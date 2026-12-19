//! Generated subtitles: the worker threads (download, recognition) and the plain data they report
//! to the window. The window side lives in `ui/speech_ui.rs`; everything that needs no process or
//! disk is in [`logic`].

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

pub mod auto;
pub mod coord;
pub mod download;
#[cfg(test)]
mod e2e;
pub mod engine;
pub mod gpu;
pub mod install;
pub mod keyring;
pub mod logic;
pub mod models;
pub mod procs;
pub mod translate;
#[cfg(test)]
mod translate_e2e;
pub mod worker;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Counts the loads of files. A job that was started for one file must do nothing when another
/// file has been loaded since: it compares the number it was started with.
static FILE_SESSION: AtomicU64 = AtomicU64::new(0);

/// The number of the file load that is current.
pub fn file_session() -> u64 {
    FILE_SESSION.load(Ordering::SeqCst)
}

/// A file is being loaded, or finished loading: everything started for the one before is stale.
pub fn file_changed() -> u64 {
    FILE_SESSION.fetch_add(1, Ordering::SeqCst) + 1
}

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
    /// An address inside `text` that the window makes clickable.
    pub link: Option<String>,
    /// Asked by a translation (its session numbers are its own), not by the generation.
    pub translation: bool,
    reply: Arc<Mutex<Option<Sender<bool>>>>,
}

impl Question {
    /// Gives the answer to the thread that waits for it. Only the first answer counts.
    pub fn answer(&self, yes: bool) {
        if let Some(reply) = lock(&self.reply).take() {
            let _ = reply.send(yes);
        }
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
        Arc::ptr_eq(&self.reply, &other.reply)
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
    /// The user said no to a question, or this computer cannot translate locally.
    Declined,
    /// What the window found ready a moment ago was not (little free memory right now, a component
    /// gone between its check and the start): nothing is wrong with the opt-in and nothing is saved.
    NotReady,
    /// The processor check found the processor too slow for translating as the video plays.
    TooSlow,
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
    /// The processor check of `session` begins.
    Calibrating {
        session: u64,
    },
    /// The processor check of `session` is over; `check` is `None` when it was aborted. A verdict
    /// measured under a debug override (`persist` false) is kept for the session only.
    Calibrated {
        session: u64,
        check: Option<lanterna_core::speech::CpuCheck>,
        persist: bool,
    },
    /// The keys of the retired online services were removed from the keyring (the real ones, not a
    /// test schema): the setting remembers it so that it is not tried again.
    CredentialsCleaned,
    /// Translation model files changed on disk (an old model removed, a slow model deleted).
    ModelsChanged,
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
    /// The stretches of the file the run has translated so far (and those it needs no translation
    /// for): the indicator shows while the position is outside them.
    Covered {
        session: u64,
        ranges: Vec<(f64, f64)>,
    },
    /// The saved translation of a subtitle was looked up for the automatic translation:
    /// `request` numbers the lookup, `srt` is the saved track (if there is one), `complete` says
    /// whether it covers the whole file.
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
    /// The hardware has been read (graphics card and processor): the settings and any start that
    /// waited for it can go on.
    Hardware,
    /// What is known about the local engine on this computer; `request` numbers the check.
    Local {
        request: u64,
        local: auto::Local,
    },
    /// The question about automatic translation was answered (`yes`, and `never`: the "don't ask
    /// again" box) or taken back by the application (`withdrawn`).
    AutoAnswer {
        path: String,
        yes: bool,
        never: bool,
        withdrawn: bool,
    },
    /// The player says which stream the subtitle to translate is.
    Source {
        session: u64,
        /// The file load the answer is for.
        file: u64,
        source: Result<(lanterna_core::speech::source::TrackSource, String), String>,
    },
}

/// The queue between the worker threads and the window: events keep their order, and the window
/// is woken once for a burst. `ui/speech_ui.rs` sets the waker; tests read the queue directly.
#[derive(Default)]
pub struct Events {
    queue: Mutex<VecDeque<SpeechEvent>>,
    /// A wake-up is already on its way.
    pending: AtomicBool,
    waker: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

impl Events {
    pub fn new() -> Arc<Events> {
        Arc::new(Events::default())
    }

    /// What to do when events are waiting (it must not run them inside the call: see
    /// [`Events::take`]). Events queued before are announced at once.
    pub fn set_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        let announce = !lock(&self.queue).is_empty();
        *lock(&self.waker) = Some(Box::new(waker));
        if announce {
            self.wake();
        }
    }

    /// Queues an event from any thread.
    pub fn push(&self, event: SpeechEvent) {
        lock(&self.queue).push_back(event);
        self.wake();
    }

    fn wake(&self) {
        // Without a waker nothing is announced: `set_waker` announces what is queued by then.
        if let Some(waker) = lock(&self.waker).as_ref()
            && !self.pending.swap(true, Ordering::SeqCst)
        {
            waker();
        }
    }

    /// Everything queued so far, oldest first.
    pub fn take(&self) -> Vec<SpeechEvent> {
        self.pending.store(false, Ordering::SeqCst);
        lock(&self.queue).drain(..).collect()
    }
}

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
    let (tx, rx) = channel();
    let question = Question {
        text,
        kind: how.0,
        link: how.1,
        translation,
        reply: Arc::new(Mutex::new(Some(tx))),
    };
    events.push(SpeechEvent::Ask { session, question });
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(answer) => return answer && !stop.load(Ordering::SeqCst),
            Err(RecvTimeoutError::Timeout) if stop.load(Ordering::SeqCst) => return false,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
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
mod tests {
    use super::*;

    #[test]
    fn events_keep_their_order_and_wake_once_per_burst() {
        let events = Events::new();
        events.push(SpeechEvent::ModelsDeleted(Some(true)));
        let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let w = Arc::clone(&woken);
        events.set_waker(move || {
            w.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(
            woken.load(Ordering::SeqCst),
            1,
            "what was queued before is announced"
        );
        events.push(SpeechEvent::ModelsDeleted(Some(false)));
        assert_eq!(
            woken.load(Ordering::SeqCst),
            1,
            "the burst has been announced already"
        );
        assert_eq!(
            events.take(),
            [
                SpeechEvent::ModelsDeleted(Some(true)),
                SpeechEvent::ModelsDeleted(Some(false))
            ]
        );
        events.push(SpeechEvent::ModelsDeleted(Some(true)));
        assert_eq!(woken.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_question_is_answered_once_and_stopping_or_dropping_means_no() {
        let events = Events::new();
        let stop = Arc::new(AtomicBool::new(false));
        let (e, s) = (Arc::clone(&events), Arc::clone(&stop));
        let asker = std::thread::spawn(move || ask_unless_stopped(&e, 7, "Download?".into(), &s));
        let question = loop {
            if let Some(SpeechEvent::Ask {
                session: 7,
                question,
            }) = events.take().pop()
            {
                break question;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(question.text, "Download?");
        question.answer(true);
        question.answer(false);
        assert!(asker.join().unwrap());

        // The window stops caring: the asker ends with no.
        let (e, s) = (Arc::clone(&events), Arc::clone(&stop));
        let asker = std::thread::spawn(move || ask_unless_stopped(&e, 8, "again".into(), &s));
        loop {
            if !events.take().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        stop.store(true, Ordering::SeqCst);
        let began = std::time::Instant::now();
        assert!(!asker.join().unwrap());
        assert!(began.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn a_dropped_question_is_a_no() {
        let events = Events::new();
        let stop = AtomicBool::new(false);
        let e = Arc::clone(&events);
        let dropper = std::thread::spawn(move || {
            loop {
                if !e.take().is_empty() {
                    return; // the event, and the question in it, is dropped
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        assert!(!ask_unless_stopped(&events, 1, "x".into(), &stop));
        dropper.join().unwrap();
    }

    #[test]
    fn the_file_session_only_goes_up() {
        let before = file_session();
        let now = file_changed();
        assert!(now > before && file_session() == now);
    }
}
