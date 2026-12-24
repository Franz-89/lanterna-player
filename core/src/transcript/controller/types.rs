//! What the transcript's controller shows.

use crate::speech::run::{Fail, Phase, TFail, TPhase};

/// Why no transcription can be started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    NotLocal,
    /// No audio of its own, or not a file that has a transcript.
    NoAudio,
    UnknownLength,
    /// A TV plays the file.
    Casting,
    /// There is no recognition engine for this system.
    NoEngine,
}

/// Where the text of the file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Text saved before is still in the controller while casting or without engine.
    Unavailable(Unavailable),
    /// Nothing saved, nothing running.
    Empty,
    Working {
        phase: Phase,
        percent: u8,
    },
    /// Part of the file is done.
    Stopped {
        percent: u8,
    },
    /// The whole file is done.
    Ready,
    /// The whole file is done and nothing was said in it.
    NoSpeech,
    Failed(Fail),
}

/// Where the translation of the text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Translation {
    None,
    /// The audio is in the language translations go into.
    SameLanguage,
    Working {
        phase: TPhase,
        percent: u8,
    },
    /// Stopped before the end: Translate goes on from there.
    Partial,
    Ready,
    Failed(TFail),
}
