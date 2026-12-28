//! Complete generated or translated subtitles, saved next to the video as `<video name>.<language>.srt`
//! so Jellyfin, other players and other computers find them. Partial entries never come here. A file
//! that is already there is never replaced: another name is tried (`.ai`, `.ai2`, ...), and a candidate
//! with the same bytes is reused. A folder that cannot be written is only logged: the cache keeps its copy.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::media::tracks::canonical_language;

/// How many names are tried (`<name>.srt`, `.ai`, `.ai2`, ...) before the subtitles stay in the cache only.
const MAX_NAMES: u32 = 50;

/// The code used in the file name: ISO 639-1 when the language has one (`ita`, `pt-BR` → `it`, `pt`), else
/// the code as it is, lowercase. `None` when nothing usable is left (empty, or characters a file name
/// should not carry).
pub fn file_language(tag: &str) -> Option<String> {
    let code = canonical_language(tag);
    (!code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .then_some(code)
}

/// The name of candidate `n` for `media`: `<name>.<lang>.srt`, then `.ai.srt`, `.ai2.srt`, ...
pub fn candidate(media: &Path, language: &str, n: u32) -> Option<PathBuf> {
    candidate_as(media, language, "srt", n)
}

/// [`candidate`] for a file of another kind: `<name>.<lang>.<extension>`, then `.ai`, `.ai2`, ...
pub fn candidate_as(media: &Path, language: &str, extension: &str, n: u32) -> Option<PathBuf> {
    let stem = media.file_stem()?;
    let mut name: OsString = stem.to_owned();
    name.push(format!(".{language}"));
    match n {
        0 => {}
        1 => name.push(".ai"),
        n => name.push(format!(".ai{n}")),
    }
    name.push(format!(".{extension}"));
    Some(media.with_file_name(name))
}

/// Saves the cache copy `srt` next to `media` when `on` (the setting `save_subtitles_next_to_video` as it was
/// when the run started); logs and returns on any problem. Call only when the entry is complete. `language` is the spoken language of a generation or the target
/// of a translation. Reads and writes the disk (possibly a share): not for the window thread.
pub fn save_complete(on: bool, srt: &Path, media: &Path, language: Option<&str>) {
    if !on {
        return;
    }
    let Some(language) = language.and_then(file_language) else {
        log::info!(
            "speech: no language for the subtitles of {}, not saved next to it",
            media.display()
        );
        return;
    };
    match write_next_to(srt, media, &language) {
        Ok(Placed::Written(path)) => log::info!("speech: subtitles saved as {}", path.display()),
        Ok(Placed::Reused(path)) => {
            log::debug!("speech: {} already holds these subtitles", path.display())
        }
        Err(e) => log::warn!(
            "speech: subtitles not saved next to {}: {e}",
            media.display()
        ),
    }
}

/// The files of `others` (paths as mpv reports them), other than `add` and those in `skip`, that hold exactly
/// the bytes of the file `add`: the copy saved next to the video that mpv loaded by itself, to be dropped when
/// the track made from `add` is shown instead. Unreadable paths (a URL, a vanished file) never match.
pub fn identical_copies(add: &str, others: &[String], skip: &[String]) -> Vec<String> {
    let Ok(wanted) = std::fs::read(add) else {
        return Vec::new();
    };
    let mut found: Vec<String> = Vec::new();
    for path in others {
        if path == add || skip.contains(path) || found.contains(path) {
            continue;
        }
        if std::fs::read(path).is_ok_and(|bytes| bytes == wanted) {
            found.push(path.clone());
        }
    }
    found
}

/// What [`write_next_to`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placed {
    Written(PathBuf),
    /// A file with the same bytes was already there.
    Reused(PathBuf),
}

/// Copies `srt` next to `media` under the first free name for `language` (see [`candidate`]).
pub fn write_next_to(srt: &Path, media: &Path, language: &str) -> std::io::Result<Placed> {
    if !media.is_file() {
        return Err(std::io::Error::other("the video is not a local file"));
    }
    let bytes = std::fs::read(srt)?;
    if bytes.is_empty() {
        return Err(std::io::Error::other("the subtitles are empty"));
    }
    write_as(&bytes, media, language, "srt")
}

/// Writes `bytes` under the first free name of `media` (see [`candidate_as`]); a file that holds them
/// already is reused. `media` only gives the folder and the name: it need not exist.
pub fn write_as(
    bytes: &[u8],
    media: &Path,
    language: &str,
    extension: &str,
) -> std::io::Result<Placed> {
    for n in 0..MAX_NAMES {
        let target = candidate_as(media, language, extension, n)
            .ok_or_else(|| std::io::Error::other("the video has no file name"))?;
        match std::fs::read(&target) {
            Ok(existing) if existing == bytes => return Ok(Placed::Reused(target)),
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                match place(&target, bytes) {
                    Ok(()) => return Ok(Placed::Written(target)),
                    // Taken by someone else since we looked: the next name.
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(e),
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("every name is taken"))
}

/// Writes `bytes` to a temporary file next to `target`, then makes it appear as `target` without
/// replacing anything: a hard link, or a rename after a last look where the file system has no links.
fn place(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = crate::common::util::temp_path(target);
    let result = (|| {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        match std::fs::hard_link(&tmp, target) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e),
            Err(_) => {
                if target.exists() {
                    return Err(std::io::ErrorKind::AlreadyExists.into());
                }
                std::fs::rename(&tmp, target)
            }
        }
    })();
    let _ = std::fs::remove_file(&tmp);
    result
}

#[cfg(test)]
mod tests;
