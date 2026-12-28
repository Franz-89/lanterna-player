//! What a Flatpak lets a command write. The app reads the whole computer but writes only in
//! `Pictures/Lanterna`, unless the user has given it a folder.

use std::path::{Path, PathBuf};

/// The name the app is installed under.
const APP_ID: &str = "io.github.franz_89.lanterna-player";

/// The folders a command may not write in, and the words that say what to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub folders: Vec<PathBuf>,
    pub message: String,
}

/// Asked before long work with the folders the new files would go to: `None` outside a Flatpak
/// and when all of them can be written. The message is said once, whatever the number of files.
pub fn refusal<'a>(folders: impl IntoIterator<Item = &'a Path>) -> Option<Refusal> {
    let info = std::fs::read_to_string("/.flatpak-info").ok()?;
    let pictures = ::dirs::picture_dir()
        .or_else(|| ::dirs::home_dir().map(|home| home.join("Pictures")))?
        .join("Lanterna");
    check(&info, &pictures, can_write, Path::exists, folders)
}

/// A folder still to be made takes the answer of the nearest one that is there.
fn can_write(folder: &Path) -> bool {
    folder
        .ancestors()
        .find(|there| there.exists())
        .is_some_and(lanterna_core::common::is_writable)
}

fn check<'a>(
    info: &str,
    pictures: &Path,
    writable: impl Fn(&Path) -> bool,
    there: impl Fn(&Path) -> bool,
    folders: impl IntoIterator<Item = &'a Path>,
) -> Option<Refusal> {
    let mut refused: Vec<PathBuf> = Vec::new();
    for folder in folders {
        if (private(info, folder) || !writable(folder)) && !refused.iter().any(|f| f == folder) {
            refused.push(folder.to_path_buf());
        }
    }
    (!refused.is_empty()).then(|| {
        let names: Vec<_> = refused.iter().map(|f| f.display().to_string()).collect();
        let grants: String = refused
            .iter()
            .map(|folder| {
                let mut grant = folder.display().to_string();
                if !there(folder) {
                    grant.push_str(":create");
                }
                format!("--filesystem={} ", quoted(&grant))
            })
            .collect();
        let message = format!(
            "lanterna: the Flatpak cannot write in {}. It can write in {} (choose it with \
             --out), or you can let it write there with:\n  \
             flatpak override --user {grants}{APP_ID}",
            names.join(", "),
            pictures.display(),
        );
        Refusal {
            folders: refused,
            message,
        }
    })
}

/// Whether `folder` is in a temporary folder that the sandbox keeps to itself: what is written
/// there is never seen outside, unless the folder was given to the app.
fn private(info: &str, folder: &Path) -> bool {
    let grants = || {
        info.lines()
            .filter_map(|line| line.strip_prefix("filesystems="))
            .flat_map(|list| list.split(';'))
            .filter(|grant| !grant.ends_with(":ro"))
            .map(|grant| grant.rsplit_once(':').map_or(grant, |(path, _)| path))
    };
    ["/tmp", "/var/tmp"].iter().any(|temporary| {
        folder.starts_with(temporary)
            && !grants().any(|path| !path.is_empty() && folder.starts_with(path))
    })
}

/// `word` as a shell takes it in one piece.
fn quoted(word: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/._-:=+,@%".contains(c);
    if word.chars().all(plain) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests;
