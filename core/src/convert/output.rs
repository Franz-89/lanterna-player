//! Where a converted file goes: its name, the temporary file it is written to and the list that
//! lets a later batch remove what a dead one left.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{Destination, Failure, Format};
use crate::common::util::{folder, lock, rename_with_retries};

#[cfg(test)]
mod tests;

/// The longest stem, in bytes, that leaves room for what a temporary name adds in the 255 bytes a
/// file name may have.
const STEM_BYTES: usize = 207;
const UNFINISHED_SUFFIX: &str = ".converting.tmp";
const JOURNAL_EXTENSION: &str = "journal";
/// How often, and how far apart, the last rename is tried: a virus scanner may hold the new file.
const RENAME_TRIES: u32 = 8;
const RENAME_PAUSE: Duration = Duration::from_millis(40);

/// Hands out names in list order, so that a batch always gives the same ones.
#[derive(Debug, Default)]
pub(crate) struct Names {
    taken: HashSet<OsString>,
}

impl Names {
    /// The first of `<name>.<ext>`, `<name> (2).<ext>`, … that no file has and this batch has not
    /// handed out.
    pub fn reserve(&mut self, source: &Path, dest: &Destination, format: Format) -> PathBuf {
        let dir = match dest {
            Destination::Beside => folder(source),
            Destination::Folder(dir) => dir,
        };
        let stem = fit_stem(source.file_stem().unwrap_or(OsStr::new("file")));
        let extension = OsStr::new(format.extension());
        let mut number = 1;
        loop {
            let target = numbered(dir, &stem, number, extension);
            if fs::symlink_metadata(&target).is_err() && self.taken.insert(name_key(&target)) {
                return target;
            }
            number += 1;
        }
    }
}

/// `<stem>.<ext>` in `dir`, or `<stem> (<number>).<ext>` from 2 on.
fn numbered(dir: &Path, stem: &OsStr, number: u32, extension: &OsStr) -> PathBuf {
    let mut name = stem.to_os_string();
    if number > 1 {
        name.push(format!(" ({number})"));
    }
    name.push(".");
    name.push(extension);
    dir.join(name)
}

/// What makes two paths the same file on the usual file system of this computer.
fn name_key(path: &Path) -> OsString {
    if cfg!(any(windows, target_os = "macos")) {
        path.to_string_lossy().to_lowercase().into()
    } else {
        path.into()
    }
}

/// `stem`, cut between two characters when it is longer than [`STEM_BYTES`].
fn fit_stem(stem: &OsStr) -> OsString {
    if stem.len() <= STEM_BYTES {
        return stem.to_os_string();
    }
    let text = stem.to_string_lossy();
    text[..text.floor_char_boundary(STEM_BYTES)].into()
}

/// A file being written; removed on drop unless published.
pub(crate) struct Unfinished {
    path: PathBuf,
    target: PathBuf,
    published: bool,
    /// Keeps the journal locked while the file is there.
    _journal: Arc<OwnJournal>,
}

impl Unfinished {
    /// Makes an empty temporary file next to `target`, listed in `journal` before it exists.
    pub fn create(target: &Path, journal: &Journal) -> Result<Unfinished, Failure> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = std::path::absolute(folder(target))?;
        let stem = fit_stem(target.file_stem().unwrap_or(OsStr::new("file")));
        loop {
            let mut name = OsString::from(".");
            name.push(&stem);
            name.push(format!(
                ".{}-{}{UNFINISHED_SUFFIX}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            let path = dir.join(name);
            // A file that is there already is not this batch's, so it must not be listed.
            if fs::symlink_metadata(&path).is_ok() {
                continue;
            }
            journal.0.add(&path)?;
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => {
                    return Ok(Unfinished {
                        path,
                        target: target.to_path_buf(),
                        published: false,
                        _journal: Arc::clone(&journal.0),
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Gives the file its final name, or the next free one when that was taken meanwhile, and
    /// returns it. The name is first claimed with an empty file, so that nothing is ever replaced;
    /// the data is not copied.
    pub fn publish(mut self) -> Result<PathBuf, Failure> {
        let stem = self.target.file_stem().unwrap_or(OsStr::new("file"));
        let extension = self.target.extension().unwrap_or_default();
        let mut target = self.target.clone();
        let mut number = 1;
        loop {
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
            {
                Ok(_) => break,
                // A folder of that name is reported as another error on some systems.
                Err(e)
                    if e.kind() == io::ErrorKind::AlreadyExists
                        || fs::symlink_metadata(&target).is_ok() =>
                {
                    number += 1;
                    target = numbered(folder(&self.target), stem, number, extension);
                }
                Err(e) => return Err(e.into()),
            }
        }
        if let Err(e) = rename_with_retries(&self.path, &target, RENAME_TRIES, RENAME_PAUSE) {
            // Only while it is still the empty file made above.
            if fs::symlink_metadata(&target).is_ok_and(|m| m.is_file() && m.len() == 0) {
                let _ = fs::remove_file(&target);
            }
            return Err(e.into());
        }
        self.published = true;
        Ok(target)
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        if !self.published
            && let Err(e) = fs::remove_file(&self.path)
            && e.kind() != io::ErrorKind::NotFound
        {
            log::warn!("convert: cannot remove {}: {e}", self.path.display());
        }
    }
}

/// One locked file for each running batch in `<cache>/convert/`, listing its unfinished files.
pub(crate) struct Journal(Arc<OwnJournal>);

impl Journal {
    /// Removes what dead batches left, then starts the list of this one.
    pub fn open(cache_dir: &Path) -> io::Result<Journal> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = cache_dir.join("convert");
        fs::create_dir_all(&dir)?;
        clear_dead(&dir);
        let name = format!(
            "{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        // Locked before it has the name of a journal, or another batch could take it for dead.
        let new = dir.join(format!("{name}.new"));
        let path = dir.join(format!("{name}.{JOURNAL_EXTENSION}"));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&new)?;
        file.try_lock()?;
        fs::rename(&new, &path)?;
        Ok(Journal(Arc::new(OwnJournal {
            path,
            file: Mutex::new(file),
        })))
    }
}

/// The journal of a running batch: locked as long as `file` is open.
struct OwnJournal {
    path: PathBuf,
    file: Mutex<File>,
}

impl OwnJournal {
    fn add(&self, unfinished: &Path) -> io::Result<()> {
        let line = journal_line(unfinished)?;
        let mut file = lock(&self.file);
        file.write_all(line.as_bytes())?;
        file.flush()
    }
}

impl Drop for OwnJournal {
    fn drop(&mut self) {
        clear(&mut lock(&self.file), &self.path);
    }
}

/// One line of a journal. The path is written as the system holds it, which need not be text.
fn journal_line(path: &Path) -> io::Result<String> {
    let mut line = serde_json::to_string(path.as_os_str())?;
    line.push('\n');
    Ok(line)
}

/// Clears the journals in `dir` that no batch holds locked.
fn clear_dead(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.extension() != Some(OsStr::new(JOURNAL_EXTENSION)) {
            continue;
        }
        let Ok(mut file) = OpenOptions::new().read(true).write(true).open(&path) else {
            continue;
        };
        if file.try_lock().is_ok() {
            clear(&mut file, &path);
        }
    }
}

/// Removes the unfinished files a journal lists, then the journal itself. It stays when one of them
/// cannot be removed, so that a later batch tries again. The caller holds its lock.
fn clear(file: &mut File, journal: &Path) {
    let mut text = Vec::new();
    if let Err(e) = file.rewind().and_then(|()| file.read_to_end(&mut text)) {
        log::warn!("convert: cannot read {}: {e}", journal.display());
        return;
    }
    let mut left = false;
    for line in text.split(|&b| b == b'\n') {
        // A line cut by a crash does not parse; its file was not made yet.
        let Ok(path) = serde_json::from_slice::<OsString>(line).map(PathBuf::from) else {
            continue;
        };
        if !path.is_absolute() || !path.file_name().is_some_and(is_unfinished_name) {
            continue;
        }
        if let Err(e) = fs::remove_file(&path)
            && e.kind() != io::ErrorKind::NotFound
        {
            log::warn!("convert: cannot remove {}: {e}", path.display());
            left = true;
        }
    }
    if !left && let Err(e) = fs::remove_file(journal) {
        log::warn!("convert: cannot remove {}: {e}", journal.display());
    }
}

/// `.<name>.<pid>-<n>.converting.tmp`, the name [`Unfinished`] gives its file.
fn is_unfinished_name(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    let Some((stem, numbers)) = name
        .strip_prefix('.')
        .and_then(|rest| rest.strip_suffix(UNFINISHED_SUFFIX))
        .and_then(|rest| rest.rsplit_once('.'))
    else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    !stem.is_empty()
        && numbers
            .split_once('-')
            .is_some_and(|(pid, n)| digits(pid) && digits(n))
}
