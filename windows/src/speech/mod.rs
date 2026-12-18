//! Generated subtitles on Windows: the worker threads (download, recognition) and the plain data
//! they report to the window. The window side lives in `app/speech_ui.rs`; everything that needs
//! no process or disk is in [`logic`].

use std::path::{Path, PathBuf};

pub mod gpu;
pub mod install;
pub mod logic;
pub mod procs;
pub mod worker;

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
    /// A file that was opened has generated subtitles from before.
    Cached { path: String, srt: PathBuf, language: Option<String> },
    /// `sub-add` ran for the SRT of the file at `path`; `id` is the track it got.
    TrackAdded { path: String, id: Option<i64> },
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
