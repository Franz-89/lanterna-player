//! Which `whisper-server` (or `llama-server`) to run. On Windows it is always the one in the models
//! folder, downloaded when it is not there; on Linux and macOS several can exist, and [`search`] says
//! which one wins.

use std::path::PathBuf;

use super::catalog::Component;

#[cfg(unix)]
mod search;
#[cfg(unix)]
pub use search::*;

/// A `whisper-server` that can be started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engine {
    pub exe: PathBuf,
    /// The program may use the graphics card; when false it is started for the processor only.
    pub gpu: bool,
}

/// What the search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    Found(Engine),
    /// None is installed: this component can be downloaded (once the user agrees).
    Download(&'static Component),
    /// None is installed and none can be downloaded here.
    Unavailable,
}

/// Which program [`resolve_runtime_here`] looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeKind {
    /// `whisper-server`, the engine of the recognition.
    Whisper,
    /// `llama-server`, the engine of the local translation. The Flatpak ships none and never downloads
    /// one, so the automatic translation is not available there.
    Llama,
}

/// The engine of the models folder `models`, or the one to download into it.
#[cfg(not(unix))]
pub fn resolve_runtime_here(models: &std::path::Path, kind: RuntimeKind) -> Resolution {
    let component = match kind {
        RuntimeKind::Whisper => super::catalog::whisper_runtime(),
        RuntimeKind::Llama => super::catalog::llama_runtime(),
    };
    match component {
        Some(component) if component.installed(models) => {
            component.adopt_unrecorded(models);
            Resolution::Found(Engine {
                exe: component.main_file(models),
                gpu: true,
            })
        }
        Some(component) => Resolution::Download(component),
        None => Resolution::Unavailable,
    }
}

#[cfg(all(test, windows))]
mod tests;
