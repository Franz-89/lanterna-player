//! What goes into the transcript's controller, what comes out of it, what it shows, and which feature
//! an event of the runs belongs to.

use std::path::PathBuf;

use crate::settings::Settings;
use crate::speech::catalog::CpuCheck;
use crate::speech::request::{RecognitionRequest, TranslationLookup, TranslationRequest};
use crate::speech::run::{Fail, Lookup, Phase, Question, SpeechEvent, TFail, TPhase};

/// Runs of the transcript count from here, so that an event names its feature.
pub const FIRST_SESSION: u64 = 1 << 32;

/// Which controller an event of the runs is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Subtitles,
    Transcript,
    Both,
}

/// The feature whose run the event belongs to; `Both` when the event carries no session: each
/// controller takes the answers to what it asked and drops the others.
pub fn owner(event: &SpeechEvent) -> Owner {
    match event.session() {
        Some(session) if session >= FIRST_SESSION => Owner::Transcript,
        Some(_) => Owner::Subtitles,
        None => Owner::Both,
    }
}

/// The loaded file.
#[derive(Debug, Clone, PartialEq)]
pub struct Media {
    pub path: String,
    /// 0 while it is not known.
    pub duration: f64,
    /// A file on a disk.
    pub local: bool,
    /// Its kind of media has a transcript (`MediaProfile::transcript`).
    pub transcript: bool,
    /// Index among the file's own audio streams of the one playing.
    pub audio_index: Option<u32>,
}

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
    /// Text saved before is still in [`super::Controller::lines`] while casting or without engine.
    Unavailable(Unavailable),
    /// Nothing saved, nothing running.
    Empty,
    /// The saved text was found and its lines are being read.
    Reading,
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
    Working {
        phase: TPhase,
        percent: u8,
    },
    /// Stopped before the end: Translate goes on from there.
    Partial,
    Ready,
    Failed(TFail),
}

/// What happened.
#[derive(Debug)]
pub enum Input<'a> {
    /// Reported before any other input when it changed.
    Surroundings {
        settings: &'a Settings,
        /// The language code of the interface.
        interface: &'a str,
        /// A TV plays the file.
        casting: bool,
        /// The models are being deleted (`deleting` of the subtitle controller).
        models_deleting: bool,
    },
    /// A file was asked for. `file` is the new number of the load (see `events::file_changed`).
    Opening {
        file: u64,
    },
    /// The file asked for could not be opened and the one before, if any, plays on. `loading`: yet
    /// another one is on its way.
    OpenRefused {
        loading: bool,
    },
    /// A file is loaded. Said again with the same number when something about it got known.
    Loaded {
        file: u64,
        media: Media,
    },
    /// Nothing is loaded any more.
    Closed {
        file: u64,
    },
    /// The audio stream playing, among the file's own ones.
    AudioStream(Option<u32>),
    Playback {
        position: f64,
    },
    /// "Transcribe", "Continue" or "Try again".
    Start,
    Stop,
    /// A language of the translation menu was chosen (`menu::transcript_language_menu`).
    Translate(String),
    StopTranslation,
    ShowTranslations(bool),
    /// Something a thread of a run says.
    Event(SpeechEvent),
    /// The window closes: from now on nothing is done any more.
    Shutdown,
}

/// What is to be done, in this order. The runs are started with [`super::super::caller`].
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Recognise(RecognitionRequest),
    Translate(TranslationRequest),
    StopRecognition,
    StopTranslation,
    LookUp(Lookup),
    LookUpTranslation(TranslationLookup),
    /// Answered with [`SpeechEvent::Cues`].
    ReadCues {
        request: u64,
        srt: PathBuf,
    },
    /// A thread asks; the answer goes to the question itself.
    Ask(Question),
    /// Keep the measured speed of the turbo model in the settings.
    KeepTurboSpeed(f64),
    /// A run ended with everything done: say these words to a screen reader. Nothing is drawn.
    Announce(&'static str),
    /// Keep the chosen language of the transcript (`Settings::transcript_language`) in the settings.
    KeepTranscriptLanguage(String),
    /// Keep the processor check in the settings.
    KeepCpuCheck(CpuCheck),
    /// What was asked for cannot start while the models are deleted: say it as the subtitles do
    /// (their `Notice::ModelsBusy`).
    ModelsBusy,
    /// Status, lines or current line changed: draw again.
    Changed,
}
