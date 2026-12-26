//! Where a converted file goes: its name, the temporary file it is written to and the list that
//! lets a later batch remove what a dead one left.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{Destination, Failure, Format};
use crate::common::util::{folder, lock};

#[cfg(test)]
mod tests;

/// The longest stem, in bytes, that leaves room for what a temporary name adds in the 255 bytes a
/// file name may have.
const STEM_BYTES: usize = 207;
const UNFINISHED_SUFFIX: &str = ".converting.tmp";
/// What the name of a claim on its way to be removed ends with. Not that of a temporary file:
/// what has this name may be a finished file, which clearing must not remove.
const ASIDE_SUFFIX: &str = ".converting.aside";
const JOURNAL_EXTENSION: &str = "journal";
/// A journal that is not locked yet.
const NEW_EXTENSION: &str = "new";
/// How many names are tried for a new journal.
const JOURNAL_TRIES: u32 = 8;
/// How often, and how far apart, the last rename is tried: a virus scanner may hold the new file.
const RENAME_TRIES: u32 = 8;
const RENAME_PAUSE: Duration = Duration::from_millis(40);
/// How long a journal waits for a folder it lists, on a disk that may come back.
const AWAY_LIMIT: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// How long the start and the end of a batch wait for what journals list to be removed: a network
/// path that does not answer says so only after tens of seconds.
const CLEAR_WAIT: Duration = Duration::from_millis(500);

/// Hands out names in list order, so that a batch always gives the same ones.
#[derive(Debug, Default)]
pub(crate) struct Names {
    taken: Taken,
}

/// The names a batch has handed out, shared with its reservations.
type Taken = Arc<Mutex<HashSet<OsString>>>;

impl Names {
    /// The first of `<name>.<ext>`, `<name> (2).<ext>`, … that no file has and this batch has not
    /// handed out.
    pub fn reserve(&mut self, source: &Path, dest: &Destination, format: Format) -> Reservation {
        let dir = match dest {
            Destination::Beside => folder(source),
            Destination::Folder(dir) => dir,
        };
        let mut reservation = Reservation {
            dir: dir.to_path_buf(),
            stem: fit_stem(source.file_stem().unwrap_or(OsStr::new("file"))),
            extension: format.extension(),
            number: 1,
            taken: Arc::clone(&self.taken),
        };
        loop {
            let target = reservation.target();
            if fs::symlink_metadata(&target).is_err() && lock(&self.taken).insert(name_key(&target))
            {
                return reservation;
            }
            reservation.number += 1;
        }
    }
}

/// The name one file of a batch was given.
#[derive(Debug, Clone)]
pub(crate) struct Reservation {
    dir: PathBuf,
    /// Without the number.
    stem: OsString,
    extension: &'static str,
    number: u32,
    taken: Taken,
}

impl Reservation {
    pub fn target(&self) -> PathBuf {
        self.numbered(self.number)
    }

    fn numbered(&self, number: u32) -> PathBuf {
        numbered(&self.dir, &self.stem, number, self.extension)
    }
}

/// `<stem>.<ext>` in `dir`, or `<stem> (<number>).<ext>` from 2 on.
fn numbered(dir: &Path, stem: &OsStr, number: u32, extension: &str) -> PathBuf {
    let mut name = stem.to_os_string();
    if number > 1 {
        name.push(format!(" ({number})"));
    }
    name.push(".");
    name.push(extension);
    dir.join(name)
}

/// What makes two paths the same file on the usual file system of this computer.
pub(super) fn name_key(path: &Path) -> OsString {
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
    reservation: Reservation,
    published: bool,
    /// Keeps the journal locked while the file is there.
    journal: Arc<OwnJournal>,
}

impl Unfinished {
    /// Makes an empty temporary file in the folder of the reserved name, listed in `journal` before
    /// it exists.
    pub fn create(reservation: &Reservation, journal: &Journal) -> Result<Unfinished, Failure> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = std::path::absolute(folder(&reservation.target()))?;
        loop {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = dir.join(temporary_name(&reservation.stem, std::process::id(), n));
            // A file that is there already is not this batch's, so it must not be listed.
            if fs::symlink_metadata(&path).is_ok() {
                continue;
            }
            journal.0.add(&Line::Unfinished(path.clone().into()))?;
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => {
                    return Ok(Unfinished {
                        path,
                        reservation: reservation.clone(),
                        published: false,
                        journal: Arc::clone(&journal.0),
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
    pub fn publish(self) -> Result<PathBuf, Failure> {
        self.publish_with(|from, to| fs::rename(from, to))
    }

    fn publish_with(
        mut self,
        mut rename: impl FnMut(&Path, &Path) -> io::Result<()>,
    ) -> Result<PathBuf, Failure> {
        let mut number = self.reservation.number;
        loop {
            let target = self.claim(&mut number)?;
            let mut attempt = 1;
            loop {
                let Err(e) = rename(&self.path, &target) else {
                    self.release(&target);
                    self.published = true;
                    return Ok(target);
                };
                if attempt >= RENAME_TRIES {
                    self.give_up(&target);
                    return Err(e.into());
                }
                attempt += 1;
                std::thread::sleep(RENAME_PAUSE);
                if !is_empty_file(&target) {
                    break;
                }
            }
            self.release(&target);
            number += 1;
        }
    }

    /// Makes an empty file under the first name, from `number` on, that is free: the reserved one,
    /// or one that the batch has handed to no other file.
    fn claim(&self, number: &mut u32) -> Result<PathBuf, Failure> {
        loop {
            let target = self.reservation.numbered(*number);
            let ours = *number == self.reservation.number
                || lock(&self.reservation.taken).insert(name_key(&target));
            // A file that is there already must not be listed as claimed.
            if ours && fs::symlink_metadata(&target).is_err() {
                let listed = std::path::absolute(&target)?;
                self.journal.add(&Line::Claimed(listed.into()))?;
                match OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&target)
                {
                    Ok(_) => return Ok(target),
                    Err(e) => {
                        self.release(&target);
                        // A folder of that name is reported as another error on some systems.
                        if e.kind() != io::ErrorKind::AlreadyExists
                            && fs::symlink_metadata(&target).is_err()
                        {
                            return Err(e.into());
                        }
                    }
                }
            }
            *number += 1;
        }
    }

    /// Removes the file made by the claim of `target`, only while it is still that empty file. A
    /// claim whose file cannot be removed stays listed, so that clearing tries again.
    fn give_up(&self, target: &Path) {
        if is_empty_file(target)
            && let Err(e) = fs::remove_file(target)
            && e.kind() != io::ErrorKind::NotFound
        {
            log::warn!("convert: cannot remove {}: {e}", target.display());
            return;
        }
        self.release(target);
    }

    /// Lists that the name `target` is not claimed any more. Should that fail, clearing still
    /// removes nothing but an empty file.
    fn release(&self, target: &Path) {
        let released = std::path::absolute(target)
            .and_then(|path| self.journal.add(&Line::Released(path.into())));
        if let Err(e) = released {
            log::warn!("convert: cannot update the journal: {e}");
        }
    }
}

/// The name of a temporary file of the process `pid`, with a random part: process ids repeat, in
/// a sandbox from one run to the next, and a journal that is cleared late may list the file of a
/// process with the same one. `n`, the files made before, stands in should the system give none.
fn temporary_name(stem: &OsStr, pid: u32, n: u64) -> OsString {
    let mut name = OsString::from(".");
    name.push(stem);
    let part = getrandom::u64().unwrap_or(n);
    name.push(format!(".{pid}-{part:016x}{UNFINISHED_SUFFIX}"));
    name
}

/// Whether `path` is a regular file, not a link, with nothing in it.
fn is_empty_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() == 0)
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
    /// Starts the list of this batch and removes what dead ones left.
    pub fn open(cache_dir: &Path) -> io::Result<Journal> {
        Journal::open_clearing(cache_dir, clear_dead)
    }

    /// [`Journal::open`] with `clearing` in place of the removal of what dead batches left.
    fn open_clearing(
        cache_dir: &Path,
        clearing: impl FnOnce(&Path) + Send + 'static,
    ) -> io::Result<Journal> {
        let dir = cache_dir.join("convert");
        fs::create_dir_all(&dir)?;
        // Random, as a journal that was kept may carry the process id of this one.
        let (path, file) = new_journal(&dir, || {
            let random = getrandom::u64().unwrap_or_default();
            format!("{}-{random:016x}", std::process::id())
        })?;
        // Once this one is locked, so that it is not taken for dead.
        off_thread(move || clearing(&dir));
        Ok(Journal(Arc::new(OwnJournal {
            path,
            file: Arc::new(Mutex::new(file)),
        })))
    }
}

/// Runs `clearing` on a thread of its own and waits for it for [`CLEAR_WAIT`] at most: it goes on
/// past that, and what it has not removed when Lanterna closes is left to a later batch.
fn off_thread(clearing: impl FnOnce() + Send + 'static) {
    // Nothing is sent: the end of the thread closes the channel.
    let (running, ended) = mpsc::channel::<()>();
    let spawned = thread::Builder::new()
        .name("convert journal".into())
        .spawn(move || {
            let _running = running;
            clearing();
        });
    match spawned {
        Ok(_) => {
            let _ = ended.recv_timeout(CLEAR_WAIT);
        }
        Err(e) => log::warn!("convert: cannot start a thread: {e}"),
    }
}

/// Makes a locked journal under a name from `name` that no other one has.
fn new_journal(dir: &Path, mut name: impl FnMut() -> String) -> io::Result<(PathBuf, File)> {
    let mut failed = io::Error::from(io::ErrorKind::AlreadyExists);
    for _ in 0..JOURNAL_TRIES {
        let stem = name();
        // Locked before it has the name of a journal, or another batch could take it for dead.
        let new = dir.join(format!("{stem}.{NEW_EXTENSION}"));
        let path = dir.join(format!("{stem}.{JOURNAL_EXTENSION}"));
        if fs::symlink_metadata(&path).is_ok() {
            continue;
        }
        let file = match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&new)
        {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        // Another batch that is clearing may lock or remove it first.
        let locked = file.try_lock().map_err(io::Error::from);
        match locked.and_then(|()| fs::rename(&new, &path)) {
            Ok(()) => return Ok((path, file)),
            Err(e) => {
                drop(file);
                let _ = fs::remove_file(&new);
                failed = e;
            }
        }
    }
    Err(failed)
}

/// The journal of a running batch: locked as long as `file` is open.
struct OwnJournal {
    path: PathBuf,
    /// Shared with the thread that clears it, which keeps it locked until it has.
    file: Arc<Mutex<File>>,
}

impl OwnJournal {
    fn add(&self, line: &Line) -> io::Result<()> {
        let line = journal_line(line)?;
        let mut file = lock(&self.file);
        file.write_all(line.as_bytes())?;
        file.flush()
    }
}

impl Drop for OwnJournal {
    fn drop(&mut self) {
        let (file, path) = (Arc::clone(&self.file), std::mem::take(&mut self.path));
        off_thread(move || clear(&mut lock(&file), &path));
    }
}

/// What a journal says about an absolute path, written as the system holds it, which need not be
/// text.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Line {
    /// A temporary file of the batch.
    Unfinished(OsString),
    /// A final name about to be taken with an empty file.
    Claimed(OsString),
    /// A claimed name that holds the finished file, or was given up.
    Released(OsString),
}

/// A line begins with its line break, so that it never continues one that was cut.
fn journal_line(line: &Line) -> io::Result<String> {
    Ok(format!("\n{}", serde_json::to_string(line)?))
}

/// The whole lines of a journal. One cut by a crash does not parse; its file was not made yet.
fn parse(text: &[u8]) -> impl Iterator<Item = Line> {
    text.split(|&b| b == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
}

fn read_all(file: &mut File) -> io::Result<Vec<u8>> {
    let mut text = Vec::new();
    file.rewind()?;
    file.read_to_end(&mut text)?;
    Ok(text)
}

/// Clears the journals in `dir` that no batch holds locked, and those that never got their name.
fn clear_dead(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        let new = path.extension() == Some(OsStr::new(NEW_EXTENSION));
        if !new && path.extension() != Some(OsStr::new(JOURNAL_EXTENSION)) {
            continue;
        }
        let Ok(mut file) = OpenOptions::new().read(true).write(true).open(&path) else {
            continue;
        };
        if file.try_lock().is_err() {
            continue;
        }
        if !new {
            clear(&mut file, &path);
        } else if let Err(e) = fs::remove_file(&path) {
            log::warn!("convert: cannot remove {}: {e}", path.display());
        }
    }
}

/// Removes what a journal lists and was left behind, then the journal itself: the temporary files,
/// and the claimed names that are still empty. It stays when one of them cannot be removed, so that
/// a later batch tries again, and while the folder of one is not there, for [`AWAY_LIMIT`] from the
/// last line of the journal. The caller holds its lock.
fn clear(file: &mut File, journal: &Path) {
    let text = match read_all(file) {
        Ok(text) => text,
        Err(e) => {
            log::warn!("convert: cannot read {}: {e}", journal.display());
            return;
        }
    };
    let mut unfinished = Vec::new();
    let mut claimed = HashSet::new();
    for line in parse(&text) {
        match line {
            Line::Unfinished(path) => unfinished.push(PathBuf::from(path)),
            Line::Claimed(path) => {
                claimed.insert(PathBuf::from(path));
            }
            Line::Released(path) => {
                claimed.remove(Path::new(&path));
            }
        }
    }
    let temporary = unfinished
        .iter()
        .filter(|path| path.file_name().is_some_and(is_unfinished_name));
    let listed = temporary
        .map(|path| (path, false))
        .chain(claimed.iter().map(|path| (path, true)));
    // Asked once each: a list may be long and its disk slow to say no.
    let mut folders = HashMap::new();
    let (mut left, mut away) = (false, false);
    for (path, claim) in listed.filter(|(path, _)| path.is_absolute()) {
        let there = folders
            .entry(folder(path))
            .or_insert_with_key(|folder| folder.is_dir());
        if !*there {
            away = true;
        } else if let Err(e) = match claim {
            true => remove_claim(path, |_| {}),
            false => fs::remove_file(path),
        } && e.kind() != io::ErrorKind::NotFound
        {
            log::warn!("convert: cannot remove {}: {e}", path.display());
            left = true;
        }
    }
    let expired = || {
        let age = file.metadata().and_then(|m| m.modified());
        age.is_ok_and(|then| then.elapsed().is_ok_and(|age| age > AWAY_LIMIT))
    };
    if !left
        && (!away || expired())
        && let Err(e) = fs::remove_file(journal)
    {
        log::warn!("convert: cannot remove {}: {e}", journal.display());
    }
}

/// Where [`remove_claim`] is, told to what a test has step in there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moment {
    /// The claim has been seen empty.
    Seen,
    /// It is out of its place, and not yet removed.
    Aside,
}

/// Removes the empty file a claim made at `path`, never a file with something in it. A finished
/// file may take that name at any moment, of this process or of another, and there is no removal
/// of a file only while it is empty: so it is first moved to a name of its own, where nothing else
/// writes, and looked at there.
fn remove_claim(path: &Path, mut at: impl FnMut(Moment)) -> io::Result<()> {
    if !is_empty_file(path) {
        return Ok(());
    }
    at(Moment::Seen);
    let random = getrandom::u64().map_err(io::Error::other)?;
    let aside = folder(path).join(format!(".{random:016x}{ASIDE_SUFFIX}"));
    fs::rename(path, &aside)?;
    at(Moment::Aside);
    if is_empty_file(&aside) {
        fs::remove_file(&aside)
    } else {
        put_back(&aside, path).inspect_err(|_| {
            log::warn!("convert: a finished file is left as {}", aside.display());
        })
    }
}

/// Gives the file at `aside` the name `path` again, or that name with a number when it has been
/// taken meanwhile: the name is claimed first, so that nothing is replaced.
fn put_back(aside: &Path, path: &Path) -> io::Result<()> {
    let stem = path.file_stem().unwrap_or(OsStr::new("file"));
    let extension = path.extension().and_then(OsStr::to_str).unwrap_or_default();
    let mut number = 1;
    loop {
        let target = numbered(folder(path), stem, number, extension);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(_) => return fs::rename(aside, &target),
            Err(e) if fs::symlink_metadata(&target).is_err() => return Err(e),
            // A file or a folder has the name.
            Err(_) => number += 1,
        }
    }
}

/// `.<name>.<pid>-<random>.converting.tmp`, the name [`temporary_name`] makes.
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
    let hex = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit());
    !stem.is_empty()
        && numbers
            .split_once('-')
            .is_some_and(|(pid, part)| digits(pid) && hex(part))
}
