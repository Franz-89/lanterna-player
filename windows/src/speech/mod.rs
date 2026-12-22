//! Generated subtitles on Windows: what the worker threads of `lanterna_core::speech` need from this
//! system ([`platform`]), the words they show, the hardware they run on, and the window side
//! (`speech_ui.rs`, `translate_ui.rs`, `auto_translate_ui.rs`).

use std::path::{Path, PathBuf};

pub mod auto_translate_ui;
pub mod credential;
pub mod speech_ui;
pub mod translate_ui;

pub mod auto;
pub mod gpu;
pub mod logic;
pub mod models;
pub mod platform;
pub mod procs;
pub mod translate;

pub use lanterna_core::speech::events::{file_changed, file_session};
pub use lanterna_core::speech::install::Part;
pub use lanterna_core::speech::run::{
    Dirs, Fail, Outcome, Phase, SpeechEvent, TFail, TOutcome, TPhase, TranslateEvent,
};

/// `%LOCALAPPDATA%\Lanterna\models` and `...\subtitles`. A debug build started with
/// `--profile-dir` keeps both inside it (or the models in `--models-dir`), so a test never
/// touches the real ones.
pub fn resolve_dirs(data_dir: &Path, profile: bool, models_override: Option<PathBuf>) -> Dirs {
    let debug_profile = cfg!(debug_assertions) && profile;
    let models = match models_override {
        Some(dir) if cfg!(debug_assertions) => dir,
        _ if debug_profile => data_dir.join("models"),
        _ => lanterna_core::speech::default_models_dir(),
    };
    let subtitles = if debug_profile {
        data_dir.join("subtitles")
    } else {
        lanterna_core::speech::default_subtitles_dir()
    };
    Dirs {
        models,
        subtitles,
        data: data_dir.to_path_buf(),
    }
}

#[cfg(test)]
mod tests;
