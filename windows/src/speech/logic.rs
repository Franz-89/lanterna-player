//! The shared decisions of `lanterna_core::speech` the window code uses, under one name, and the ones
//! Windows decides in its own way.

pub use lanterna_core::speech::catalog::{
    legacy_translation_bytes, legacy_translation_files, megabytes, total_bytes,
};
pub use lanterna_core::speech::model_policy::Gpu;
pub use lanterna_core::speech::run::models_busy;
pub use lanterna_core::speech::source::{
    TranslateAvail, audio_stream_index, follows_audio, generated_source, has_audio, is_image_codec,
    translate_avail, translation_target,
};
pub use lanterna_core::speech::translate::TranslateFail;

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

/// A saved generated subtitle may be looked up for a file that just loaded: it is local and has an
/// audio stream of its own. The audio track selected is not known yet at that point (the state still
/// belongs to the file before); `speech_state` waits for it before the lookup starts.
pub fn cache_lookup_possible(tracks: &[lanterna_core::media::tracks::Track], local: bool) -> bool {
    local && has_audio(tracks)
}

#[cfg(test)]
mod tests;
