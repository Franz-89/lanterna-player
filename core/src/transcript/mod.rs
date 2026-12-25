//! The transcript of an audio file: its phrases and their translation, over what
//! [`crate::speech`] recognizes and translates. [`controller`] is the state machine every application
//! drives, [`lines`] the phrases, [`save`] the file they are written to, [`shell`] what every application does around the
//! controller.

pub mod controller;
pub mod lines;
pub mod save;
pub mod shell;

use crate::common::messages::Word;
use crate::speech::request::{Caller, Phrases};

/// What a run for the transcript of an audio file is asked with: nothing is saved anywhere when it
/// completes.
pub fn caller() -> Caller {
    Caller {
        confirm_recognition: Word::TranscriptConfirmDownload,
        confirm_translation: Word::TranscriptConfirmTranslation,
        prompt_lines: "lines of a transcript",
        phrases: Some(Phrases {
            max_width: 120,
            max_secs: 12.0,
        }),
        on_complete: None,
    }
}
