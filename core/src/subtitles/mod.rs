//! The generated and translated subtitles of a film, built on the recognition and the translation of
//! [`crate::speech`]: the state machine every application drives ([`controller`]) and what carries out
//! its work without a window ([`driver`]), the choices made from the tracks of the player ([`source`]),
//! the automatic translation ([`auto_translate`]) and the copies saved next to the video ([`sidecar`]).

pub mod auto_translate;
pub mod controller;
#[cfg(feature = "pinned-download")]
pub mod driver;
pub mod sidecar;
pub mod source;

use std::sync::Arc;

use crate::common::messages::Word;
use crate::speech::request::{Caller, Completed, OnComplete};

/// What a run for the subtitles of a film is asked with. `save_next_to_video`: the finished
/// subtitles are copied next to the video (the setting when the run started).
pub fn caller(save_next_to_video: bool) -> Caller {
    let save: OnComplete = Arc::new(move |done: Completed<'_>| {
        sidecar::save_complete(save_next_to_video, done.srt, done.media, done.language);
    });
    Caller {
        confirm_recognition: Word::SpeechConfirmDownload,
        confirm_translation: Word::TranslationConfirmDownload,
        phrases: None,
        prompt_lines: "subtitle lines",
        on_complete: Some(save),
    }
}
