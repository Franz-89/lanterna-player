//! Where ffmpeg is.

use std::path::PathBuf;

/// The ffmpeg shipped beside the player.
pub(crate) fn bundled_ffmpeg() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name("ffmpeg.exe"))
}
