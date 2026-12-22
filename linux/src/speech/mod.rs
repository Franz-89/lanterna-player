//! Generated subtitles on Linux: what the worker threads of `lanterna_core::speech` need from this
//! system ([`platform`]), the words they show, the hardware they run on, and the window side
//! (`speech_ui.rs`).

#[cfg(test)]
mod e2e;
pub mod gpu;
pub mod keyring;
pub mod logic;
pub mod models;
pub mod platform;
pub mod translate;
#[cfg(test)]
mod translate_e2e;

pub use lanterna_core::speech::controller::Input;
pub use lanterna_core::speech::events::file_changed;
pub use lanterna_core::speech::install::Part;
pub use lanterna_core::speech::run::{
    AskKind, Dirs, Fail, Phase, Question, SpeechEvent, SpeechEvents as Events, TFail, TPhase,
    TranslateEvent,
};

pub(crate) mod speech_ui;
