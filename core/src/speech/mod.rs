//! Recognition of speech and translation of text, for every feature that asks: the component catalog,
//! the SRT model, the on-disk cache, the chunk planner and the clients of `whisper-server` and of the
//! local chat server (`llama-server`); and, with the `pinned-download` feature, the worker threads
//! of the two runs ([`worker`], [`translate_worker`]) over what an application gives them
//! ([`platform`]), started through [`runner`]. What is asked is plain data ([`request`]). The module
//! knows none of its callers.

pub mod cache;
pub mod catalog;
pub mod coord;
pub mod events;
pub mod follow;
pub mod generation;
pub mod hardware;
#[cfg(feature = "pinned-download")]
pub mod host;
pub mod http;
pub mod install;
pub mod lang;
pub mod model_policy;
pub mod planner;
#[cfg(feature = "pinned-download")]
pub mod platform;
pub mod process;
pub mod request;
pub mod run;
pub mod runner;
pub mod runtime;
#[cfg(feature = "pinned-download")]
mod server;
pub mod source;
pub mod srt;
#[cfg(test)]
mod tests;
pub mod texts;
pub mod translate;
#[cfg(feature = "pinned-download")]
pub mod translate_worker;
pub mod translation;
pub mod whisper;
#[cfg(feature = "pinned-download")]
pub mod worker;

use thiserror::Error;

/// Every failure of the speech clients. Plain data only.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SpeechError {
    #[error("i/o error: {0}")]
    Io(String),
    #[error("timed out")]
    Timeout,
    #[error("http error: {0}")]
    Http(String),
    /// The body is kept for the caller's eyes only: it can echo what was sent, so it is not in the text
    /// of the error, which ends up in logs.
    #[error("server answered {code}")]
    Status { code: u16, body: String },
    #[error("cannot understand the answer: {0}")]
    Parse(String),
    /// The model's answer did not map back to the batch; the caller retries line by line.
    #[error("translation batch does not match: {0}")]
    BadBatch(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
}

impl From<std::io::Error> for SpeechError {
    fn from(e: std::io::Error) -> Self {
        if crate::common::util::is_timeout(e.kind()) {
            SpeechError::Timeout
        } else {
            SpeechError::Io(e.to_string())
        }
    }
}

/// Seed of the multipart boundary: unique enough per request.
pub(crate) fn boundary_seed() -> u64 {
    crate::common::util::fnv1a64(format!("{:?}", std::time::SystemTime::now()).as_bytes())
}

pub use cache::{SubtitleCache, cache_key, cache_key_for_file, default_subtitles_dir};
pub use catalog::{
    Component, ComponentKind, CpuCheck, ModelChoice, TranslationChoice, TranslationModel,
    WhisperModel, auto_model, default_models_dir,
};
pub use planner::{PlanRequest, clip_to_chunk, next_chunk};
pub use srt::Cue;

pub use translate::{ChatClient, HttpTransport, LocalHttp, Translated};
pub use whisper::Transcript;
