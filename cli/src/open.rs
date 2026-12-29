//! Arguments that are no command: files and addresses for the player.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use crate::output::Output;
use crate::{DONE, FAILED, USAGE};

/// Opens the player with what `args` name. A file that is not there is said, and the others are
/// opened all the same; a lone word that is no file is taken for a command written wrong.
pub(crate) fn open_files(args: &[OsString], open: &dyn Fn(&[PathBuf]) -> io::Result<()>) -> i32 {
    let given: Vec<PathBuf> = args.iter().map(PathBuf::from).collect();
    // The shells of Windows pass a pattern as it is.
    #[cfg(windows)]
    let given = crate::files::expand(&given);
    let (there, missing): (Vec<PathBuf>, Vec<PathBuf>) = given
        .into_iter()
        .partition(|path| is_address(path) || path.exists());
    let mut out = Output::new(false, false);
    if let Some(word) = missing.iter().find(|path| !looks_like_a_file(path)) {
        out.message(&format!(
            "lanterna: '{}' is neither a file nor a command\n\n\
             The commands are convert, info, subtitles and transcribe.\n\
             To open files: lanterna [file...]\n\
             For help: lanterna --help",
            word.display()
        ));
        return USAGE;
    }
    for path in &missing {
        out.message(&format!("lanterna: no such file: {}", path.display()));
    }
    if there.is_empty() && !missing.is_empty() {
        return FAILED;
    }
    if let Err(e) = open(&there) {
        out.message(&format!("lanterna: cannot open Lanterna: {e}"));
        return FAILED;
    }
    if missing.is_empty() { DONE } else { FAILED }
}

/// An address the player reads from the network, or a `file://` one.
pub(crate) fn is_address(path: &Path) -> bool {
    path.to_str().is_some_and(|text| text.contains("://"))
}

/// A name with a folder or an extension, which no command has.
fn looks_like_a_file(path: &Path) -> bool {
    !path.as_os_str().as_encoded_bytes().starts_with(b"-")
        && (path.extension().is_some() || path.components().count() > 1)
}

#[cfg(test)]
mod tests;
