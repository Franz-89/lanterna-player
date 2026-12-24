//! Where the saved file goes: a temporary file beside the original, then either a new name that
//! never replaces anything, or the place of the original.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use super::error::EditError;
use crate::image::rotate_file::{FileIdentity, install, temporary_path};

/// Copies made of one picture before a name is given up on.
const MAX_COPIES: u32 = 100_000;

/// A file that is removed when this goes, unless it was given a name.
pub(super) struct Temporary {
    path: PathBuf,
    kept: bool,
}

impl Temporary {
    /// An empty file in the folder of `beside`, with a name nobody else has.
    pub(super) fn create(beside: &Path) -> Result<Self, EditError> {
        let path = temporary_path(beside, "saving");
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok(Self { path, kept: false })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        if !self.kept {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// The name of copy number `n` (1 is the first) of the file `original`: `<stem>-edited.<ext>`,
/// then `<stem>-edited-2.<ext>`.
fn copy_name(original: &Path, n: u32, extension: &str) -> OsString {
    let mut name = original.file_stem().unwrap_or_default().to_os_string();
    name.push("-edited");
    if n > 1 {
        name.push(format!("-{n}"));
    }
    name.push(".");
    name.push(extension);
    name
}

/// Gives the finished file its final name, which must not exist: the link fails when it does, even
/// when it appears while this runs. A folder that cannot link gets a copy made with `create_new`.
fn link_new(from: &Path, to: &Path) -> io::Result<()> {
    match fs::hard_link(from, to) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => {}
        done => return done,
    }
    let mut out = OpenOptions::new().write(true).create_new(true).open(to)?;
    let copied = io::copy(&mut File::open(from)?, &mut out).and_then(|_| out.sync_all());
    if copied.is_err() {
        drop(out);
        let _ = fs::remove_file(to);
    }
    copied
}

/// The finished file `temporary` as a new file beside `original`, named `<stem>-edited.<ext>`,
/// `<stem>-edited-2.<ext>`... Nothing that exists is replaced.
pub(super) fn publish_copy(
    temporary: Temporary,
    original: &Path,
    extension: &str,
) -> Result<PathBuf, EditError> {
    let folder = original.parent().unwrap_or(Path::new(""));
    for n in 1..=MAX_COPIES {
        let target = folder.join(copy_name(original, n, extension));
        match link_new(temporary.path(), &target) {
            Ok(()) => return Ok(target),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(EditError::Failed(crate::error::CoreError::Io(
        "there are too many copies of the picture".into(),
    )))
}

/// The first name a copy of `original` would get that no file has: what a save dialog proposes.
pub(super) fn free_copy_name(original: &Path, extension: &str) -> OsString {
    let folder = original.parent().unwrap_or(Path::new(""));
    (1..=MAX_COPIES)
        .map(|n| copy_name(original, n, extension))
        .find(|name| folder.join(name).symlink_metadata().is_err())
        .unwrap_or_else(|| copy_name(original, 1, extension))
}

/// Whether `target` is the picture `original`, under this or another path.
pub(super) fn is_same_picture(target: &Path, original: &Path) -> bool {
    let (Ok(to), Ok(from)) = (fs::metadata(target), fs::metadata(original)) else {
        return false;
    };
    if fs::canonicalize(target).ok() == fs::canonicalize(original).ok() {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (to.dev(), to.ino()) == (from.dev(), from.ino()) {
            return true;
        }
    }
    // The document portal of a Flatpak shows a file of the host under another path, device and
    // number: only its name, size and time stay. A twin with all three is taken for the original.
    target.file_name() == original.file_name()
        && FileIdentity::from(&to) == FileIdentity::from(&from)
}

/// The finished file `temporary` under the name the user chose, replacing the file that has it (the
/// save dialog asked about that). A rename is atomic, and the document portal takes it.
pub(super) fn publish_at(temporary: Temporary, target: &Path) -> Result<(), EditError> {
    fs::rename(temporary.path(), target)?;
    let mut temporary = temporary;
    temporary.kept = true;
    Ok(())
}

/// The finished file `temporary` in the place of `real`, which must still be the file `expected`
/// describes. Returns the identity of the file now.
pub(super) fn publish_over(
    temporary: Temporary,
    real: &Path,
    expected: FileIdentity,
) -> Result<FileIdentity, EditError> {
    install(real, temporary.path(), expected)?;
    // The copy took the name of the original: there is nothing left to remove.
    let mut temporary = temporary;
    temporary.kept = true;
    Ok(FileIdentity::of(real)?)
}
