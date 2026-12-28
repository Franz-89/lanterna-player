//! What a feature asks of the runs, as plain data: the recognition of an audio stream, the translation
//! of a text, the lookup of a saved one; and, in [`Caller`], what differs between the features that
//! ask.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::catalog::{CpuCheck, ModelChoice, TranslationChoice};
use super::run::Source;
use crate::common::messages::Word;

/// A recognition to start.
#[derive(Debug, Clone, PartialEq)]
pub struct RecognitionRequest {
    pub session: u64,
    pub media: PathBuf,
    pub duration: f64,
    /// Index among the file's own audio streams.
    pub audio_index: u32,
    pub choice: ModelChoice,
    /// The measured speed of the turbo model, in times real time.
    pub turbo_rtf: Option<f64>,
    /// ISO 639-1 code the user fixed, or `None` to detect.
    pub language: Option<String>,
    /// The longest line wanted, in characters; `None` leaves the lines as the recognizer cuts them.
    pub max_line: Option<u32>,
    /// A name for lines of another shape, which get a saved entry of their own; `None` for the
    /// entry the applications share.
    pub variant: Option<&'static str>,
}

/// A translation to start.
#[derive(Debug, Clone, PartialEq)]
pub struct TranslationRequest {
    pub session: u64,
    pub silent: bool,
    pub setup_only: bool,
    pub force_calibration: bool,
    pub choice: TranslationChoice,
    pub verdicts: Verdicts,
    pub media: PathBuf,
    pub duration: f64,
    pub source: Source,
    pub source_tag: String,
    pub target: String,
    pub target_name: String,
}

/// A saved translation to look for.
#[derive(Debug, Clone, PartialEq)]
pub struct TranslationLookup {
    pub request: u64,
    pub path: String,
    pub duration: f64,
    pub target: String,
    pub source_tag: String,
}

/// The processor checks known: the one in the settings, and the one of this session when a debug
/// override keeps the saved one out of play.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Verdicts {
    pub saved: Option<CpuCheck>,
    pub session: Option<CpuCheck>,
}

/// A run that covered the whole file.
#[derive(Debug, Clone, Copy)]
pub struct Completed<'a> {
    /// The finished entry in the cache.
    pub srt: &'a Path,
    pub media: &'a Path,
    /// The spoken language of a recognition or the target of a translation, when it is known.
    pub language: Option<&'a str>,
}

/// Called on the thread of a run that completed with lines, once; never for one that was stopped or
/// failed, nor for one that found no speech. A translation served whole from the cache completes
/// too.
pub type OnComplete = Arc<dyn Fn(Completed<'_>) + Send + Sync>;

/// The lines of a text read on its own, such as a transcript, in place of those of a subtitle: whole
/// phrases where they fit, and nothing whisper invented where nobody speaks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Phrases {
    /// The widest line, in characters; one of a script written without spaces counts two.
    pub max_width: u32,
    /// The longest a line lasts, in seconds, where it has a place to be cut.
    pub max_secs: f64,
}

/// What differs between the features that ask for a run.
#[derive(Clone)]
pub struct Caller {
    /// The question before the download of the recognition.
    pub confirm_recognition: Word,
    /// The question before the download of the translation.
    pub confirm_translation: Word,
    /// What the lines are called in the translation prompt ("subtitle lines").
    pub prompt_lines: &'static str,
    /// How the recognized lines are shaped; `None` keeps those of a subtitle.
    pub phrases: Option<Phrases>,
    pub on_complete: Option<OnComplete>,
}
