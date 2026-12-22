//! What the Flatpak sandbox lets the app write: whether subtitles can be saved beside a video.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;

/// Whether the sandbox this process runs in has a grant that can reach the user's videos for
/// writing. Outside a Flatpak there is no sandbox, so the answer is yes. A grant of one folder
/// is counted too; whether it covers a given video is [`folder_is_writable`]'s question.
pub fn can_write_beside_videos() -> bool {
    static ANSWER: OnceLock<bool> = OnceLock::new();
    *ANSWER.get_or_init(|| match std::fs::read_to_string("/.flatpak-info") {
        Ok(info) => grants_write_to_files(&info),
        Err(_) => true,
    })
}

/// Reads the `filesystems=` line of a `/.flatpak-info` file: true when one grant is neither
/// read-only nor one of the `xdg-*` folders and special names the app asks for by itself.
fn grants_write_to_files(info: &str) -> bool {
    info.lines()
        .filter_map(|line| line.strip_prefix("filesystems="))
        .flat_map(|list| list.split(';'))
        .map(str::trim)
        .filter(|grant| !grant.is_empty())
        .any(|grant| {
            let (name, mode) = grant.rsplit_once(':').unwrap_or((grant, "rw"));
            reaches_files(name) && mode != "ro"
        })
}

/// Whether a grant of the sandbox can reach the user's own files: the whole host or home, a path,
/// or one of the folders of the user's files (`xdg-videos` and the like). The folders the app
/// asks for itself (its subfolder of Pictures for screenshots, `xdg-run`, config, data, cache) do
/// not count.
fn reaches_files(name: &str) -> bool {
    if matches!(name, "host" | "home") || name.starts_with('/') || name.starts_with("~/") {
        return true;
    }
    let folder = name.split('/').next().unwrap_or(name);
    matches!(
        folder,
        "xdg-videos"
            | "xdg-music"
            | "xdg-download"
            | "xdg-documents"
            | "xdg-desktop"
            | "xdg-public-share"
            | "xdg-pictures"
    ) && name != "xdg-pictures/Lanterna"
}

/// Whether files can be created in `dir` by this process (`access` with `W_OK`: it also says no on
/// a read-only mount, which is how the Flatpak shows the user's folders).
pub fn folder_is_writable(dir: &Path) -> bool {
    let Ok(path) = CString::new(dir.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `path` is a valid NUL-terminated string that outlives the call.
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

#[cfg(test)]
mod tests;
