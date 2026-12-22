//! The shared decisions of `lanterna_core::speech` the window code uses, under one name, and the ones
//! Windows decides in its own way.

pub use lanterna_core::speech::catalog::megabytes;
pub use lanterna_core::speech::model_policy::Gpu;
pub use lanterna_core::speech::source::TranslateAvail;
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

#[cfg(test)]
mod tests;
