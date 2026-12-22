//! The decisions of the generated subtitles that need no process, window or disk: which model to
//! use, what is still to download, progress, the audio stream of an mpv track and the arguments
//! of whisper-server. The translation helpers live here too, for the translation feature. Most of
//! them are the shared ones of `lanterna_core::speech`; what stays here is what Windows words or
//! decides in its own way.

use std::path::Path;

use lanterna_core::speech::catalog::{self, Component, TranslationModel, WhisperModel};

pub use lanterna_core::speech::catalog::{
    cleanup_legacy, legacy_translation_bytes, legacy_translation_files, megabytes, total_bytes,
};
pub use lanterna_core::speech::model_policy::{Gpu, pick_model};
pub use lanterna_core::speech::process::{
    llama_args_with_key, server_args, server_env, thread_count,
};
pub use lanterna_core::speech::source::{
    TranslateAvail, audio_stream_index, follows_audio, generated_source, has_audio, is_image_codec,
    translate_avail, translation_target,
};
pub use lanterna_core::speech::translate::{TranslateFail, translate_failure};

/// The components a run needs that are not installed, the engine first. Anything not pinned is
/// reported too: the caller refuses to download it. The Windows engine is always the bundled one.
pub fn missing_components(root: &Path, model: WhisperModel) -> Vec<&'static Component> {
    catalog::missing_components(root, Some(&catalog::WHISPER_RUNTIME), model.component())
}

/// The components a local translation needs that are not installed, the engine first.
pub fn missing_translation_components(
    root: &Path,
    model: TranslationModel,
) -> Vec<&'static Component> {
    catalog::missing_components(root, Some(&catalog::LLAMA_SERVER), model.component())
}

/// The path names a file on a disk or a network share (a drive letter or a `\\server\share` path), not a
/// stream: ffmpeg cannot cheaply read a stream twice and it has no cache key. Decided by the spelling
/// alone, so it is cheap enough for the window thread; the player loaded the file, so it is there.
pub fn is_local_file(path: &str) -> bool {
    let b = path.as_bytes();
    let drive = b.len() >= 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && (b[2] == b'\\' || b[2] == b'/');
    let unc =
        path.starts_with("\\\\") && !path.starts_with("\\\\?\\pipe") && path[2..].contains('\\');
    !path.contains("://") && (drive || unc)
}

/// A failure that retrying cannot fix. The translation stops at once: an answer that cannot be
/// understood, or a server that refuses (401, 403) or does not know the model (404).
pub fn is_final(fail: TranslateFail) -> bool {
    lanterna_core::speech::translate::is_final(fail, &[401, 403, 404])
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

/// A saved generated subtitle may be looked up for a file that just loaded: it is local and has an
/// audio stream of its own. The audio track selected is not known yet at that point (the state still
/// belongs to the file before); `speech_state` waits for it before the lookup starts.
pub fn cache_lookup_possible(tracks: &[lanterna_core::media::tracks::Track], local: bool) -> bool {
    local && has_audio(tracks)
}

#[cfg(test)]
mod tests;
