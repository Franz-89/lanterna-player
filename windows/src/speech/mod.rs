//! Generated subtitles on Windows: the worker threads (download, recognition) and the plain data
//! they report to the window. The window side lives in `app/speech_ui.rs`; everything that needs
//! no process or disk is in [`logic`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub mod auto;
pub mod coord;
pub mod gpu;
pub mod install;
pub mod logic;
pub mod models;
pub mod procs;
pub mod translate;
pub mod worker;

/// Counts the loads of files. A job that was queued for the player thread for one file must do nothing
/// when another file has been loaded since: it compares the number it was queued with.
static FILE_SESSION: AtomicU64 = AtomicU64::new(0);

/// The number of the file load that is current.
pub fn file_session() -> u64 {
    FILE_SESSION.load(Ordering::SeqCst)
}

/// A file is being loaded, or finished loading: everything queued for the one before is stale.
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

/// Why a translation failed, in the words the user gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TFail {
    /// The download of the local model failed.
    Download(Fail),
    /// The local translation engine did not start.
    Engine,
    /// The service answered with an error, or did not answer.
    Service(logic::TranslateFail),
    /// The subtitles cannot be read.
    Source,
    /// `ffmpeg.exe` is missing: an embedded subtitle cannot be read.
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
    /// The user said no to a question, or the PC cannot translate locally.
    Declined,
    /// What the window found ready a moment ago was not (little free memory right now, a component gone
    /// between its check and the start): nothing is wrong with the opt-in and nothing is saved.
    NotReady,
    /// Processor calibration was too slow for real-time local translation.
    TooSlow,
    Failed(TFail),
}

/// What the translation thread tells the window.
#[derive(Debug, Clone, PartialEq)]
pub enum TranslateEvent {
    Phase { session: u64, phase: TPhase },
    Progress { session: u64, percent: u8 },
    /// Hardware facts (GPU and CPU), probed on a worker thread. `definitive` is false while the graphics
    /// card enumeration only failed in a way that is worth retrying.
    Hardware { hardware: Arc<gpu::Hardware>, definitive: bool },
    /// The processor calibration of `session` begins.
    Calibrating { session: u64 },
    /// Processor calibration completed for `session`; `check` is `None` when it was aborted. A debug-overridden
    /// verdict (`persist` false) is kept for the session only.
    Calibrated { session: u64, check: Option<lanterna_core::speech::CpuCheck>, persist: bool },
    /// Translation model files changed on disk (legacy cleanup or slow model deletion).
    ModelsChanged,
    /// The ranges the translation cache entry covers now.
    Covered { session: u64, ranges: Vec<(f64, f64)> },
    LookupAbandoned { request: u64 },
    /// A miss also releases the question waiting on this lookup.
    Cached { request: u64, path: String, srt: Option<PathBuf>, complete: bool, target: String },
    /// Model installation check runs off the window thread.
    Readiness { request: u64, model: lanterna_core::speech::TranslationModel, missing: bool },
    /// The answer to the automatic translation question for this file.
    AutoAnswer { path: String, yes: bool, never: bool, withdrawn: bool },
    /// The translated SRT has (new) lines: add it as a track, or replace it.
    Track { session: u64, srt: PathBuf },
    /// `sub-add` ran for the translated SRT of the file at `path`, loaded as number `file`.
    TrackAdded { path: String, file: u64, id: Option<i64> },
    Finished { session: u64, outcome: TOutcome },
    /// The player says which stream the subtitle to translate is.
    Source { session: u64, source: Result<(lanterna_core::speech::source::TrackSource, String), String> },
}

/// Why a run failed, in the words the user gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fail {
    Network,
    Corrupt,
    Disk,
    Extract,
    /// A component is not pinned in this version.
    Unavailable,
    /// The recognizer did not start or kept failing.
    Engine,
    /// `ffmpeg.exe` is not next to the program.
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

/// What the threads tell the window. `session` identifies a run; events of an old one are ignored.
#[derive(Debug, Clone, PartialEq)]
pub enum SpeechEvent {
    Phase { session: u64, phase: Phase },
    Progress { session: u64, percent: u8 },
    /// The SRT has (new) lines: add it as a track, or reload it.
    Track { session: u64, srt: PathBuf, language: Option<String> },
    /// Speed of the turbo model on this PC, in times real time.
    Measured { session: u64, rtf: f64 },
    Finished { session: u64, outcome: Outcome },
    /// A file that was opened has generated subtitles from before, made from its audio stream `audio_index`.
    Cached { path: String, srt: PathBuf, language: Option<String>, audio_index: u32 },
    /// `sub-add` ran for the SRT of the file at `path`, loaded as number `file`; `id` is the track it got.
    TrackAdded { path: String, file: u64, id: Option<i64> },
    /// The delete dialog closed: `None` the user said no, else whether the models are gone.
    ModelsDeleted(Option<bool>),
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
    /// `%LOCALAPPDATA%\Lanterna\models` and `...\subtitles`. A debug build started with
    /// `--profile-dir` keeps both inside it (or the models in `--models-dir`), so a test never
    /// touches the real ones.
    pub fn resolve(data_dir: &Path, profile: bool, models_override: Option<PathBuf>) -> Dirs {
        let debug_profile = cfg!(debug_assertions) && profile;
        let models = match models_override {
            Some(dir) if cfg!(debug_assertions) => dir,
            _ if debug_profile => data_dir.join("models"),
            _ => lanterna_core::speech::default_models_dir(),
        };
        let subtitles = if debug_profile { data_dir.join("subtitles") } else { lanterna_core::speech::default_subtitles_dir() };
        Dirs { models, subtitles, data: data_dir.to_path_buf() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_debug_profile_keeps_the_folders_inside_it() {
        let data = Path::new("C:/profile");
        let normal = Dirs::resolve(data, false, None);
        assert_eq!(normal.models, lanterna_core::speech::default_models_dir());
        assert_eq!(normal.subtitles, lanterna_core::speech::default_subtitles_dir());
        let profile = Dirs::resolve(data, true, None);
        assert_eq!((profile.models, profile.subtitles), (data.join("models"), data.join("subtitles")));
        let custom = Dirs::resolve(data, true, Some("D:/models".into()));
        assert_eq!(custom.models, Path::new("D:/models"));
        assert_eq!(custom.subtitles, data.join("subtitles"));
    }
}
