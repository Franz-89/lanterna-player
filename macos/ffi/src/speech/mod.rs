//! Generated subtitles on the Mac: what the worker threads of `lanterna_core::speech` need from this
//! system ([`platform`]), the words they show and the hardware they run on. The window side is the
//! Swift `SpeechController`, driven through `speech_ctl`.

pub mod auto;
pub mod gpu;
pub mod keychain;
pub mod logic;
pub mod models;
pub mod platform;
pub mod procs;
pub mod translate;

pub use lanterna_core::speech::events::{file_changed, file_session};
pub use lanterna_core::speech::install::Part;
pub use lanterna_core::speech::run::{
    AskKind, Dirs, Fail, Outcome, Phase, Question, SpeechEvent, SpeechEvents as Events, TFail,
    TOutcome, TPhase, TranslateEvent,
};
