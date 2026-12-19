//! The decisions of the generated subtitles that need no process, window or disk: which model to
//! use, what is still to download, progress, the audio stream of an mpv track and the arguments
//! of whisper-server. The translation helpers live here too, for the translation feature. Most of
//! them are the shared ones of `lanterna_core::speech`; what stays here is what the Mac words or
//! decides in its own way.

use std::ffi::OsString;
use std::path::Path;

use lanterna_core::speech::catalog::{Component, TranslationModel, WhisperModel};
use lanterna_core::speech::model_policy::Placement;

pub use lanterna_core::speech::catalog::{
    cleanup_legacy, download_percent, legacy_translation_bytes, legacy_translation_files,
    megabytes, total_bytes,
};
pub use lanterna_core::speech::model_policy::{Gpu, pick_model};
pub use lanterna_core::speech::planner::{coverage_percent, done_ranges, gaps, realtime_factor};
pub use lanterna_core::speech::process::{IDLE_STOP_SECS, server_args, thread_count};
pub use lanterna_core::speech::source::{
    TranslateAvail, audio_stream_index, follows_audio, generated_source, has_audio, is_image_codec, is_local_file,
    shows_cached, spoken_tag, translate_avail, translation_target,
};
pub use lanterna_core::speech::translate::{TranslateFail, translate_failure};

/// The components a run needs that are not installed, the engine first. `engine` is the engine
/// component when the engine has to be downloaded (none was found on this system), else `None`.
/// Anything not pinned is reported too: the caller refuses to download it.
pub fn missing_components(
    root: &Path,
    engine: Option<&'static Component>,
    model: WhisperModel,
) -> Vec<&'static Component> {
    lanterna_core::speech::catalog::missing_components(root, engine, model.component())
}

/// The components a local translation with `model` needs that are not installed, the engine first
/// (`engine` as for [`missing_components`]).
pub fn missing_translation_components(
    root: &Path,
    engine: Option<&'static Component>,
    model: TranslationModel,
) -> Vec<&'static Component> {
    lanterna_core::speech::catalog::missing_components(root, engine, model.component())
}

/// Arguments of `llama-server` for the translation model on `127.0.0.1:<port>`: every layer on
/// the graphics card, a context for a batch of ten lines, no web page.
pub fn llama_args(model: &Path, port: u16) -> Vec<OsString> {
    lanterna_core::speech::process::llama_args(model, port, Placement::Gpu, 0)
}

/// A failure that retrying cannot fix: an answer that cannot be understood. The translation stops at once.
pub fn is_final(fail: TranslateFail) -> bool {
    lanterna_core::speech::translate::is_final(fail, &[])
}

/// What to say in the log about a failed request: the status and a fixed short reason, or the plain
/// description of a transport error. Never the body of an answer, which may repeat what was sent.
pub fn describe_failure(e: &lanterna_core::speech::SpeechError) -> String {
    lanterna_core::speech::translate::describe_failure(e, |_| None)
}

/// The models cannot be deleted while work is using them: a download, a recognizer that is starting
/// or recognizing, a translation that is starting or translating. A run that only waits for the
/// playback to move, or for the text to translate, is stopped for the deletion instead.
pub fn models_busy(generating: Option<super::Phase>, translating: Option<super::TPhase>) -> bool {
    use super::{Phase, TPhase};
    matches!(
        generating,
        Some(Phase::Preparing | Phase::Downloading(_) | Phase::Generating)
    ) || matches!(
        translating,
        Some(TPhase::Preparing | TPhase::Downloading | TPhase::Starting | TPhase::Translating)
    )
}

#[cfg(test)]
mod tests;
