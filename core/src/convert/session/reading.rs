//! What a session does on other threads: the folders it lists and resolves and the headers it
//! reads, and the inbox they leave their results in.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use super::{canonical, convertible, key};
use crate::common::priority;
use crate::common::util::lock;
use crate::convert::batch::{Event, Tools, Writer};
use crate::convert::plan::{Plan, plan_media};
use crate::convert::read::{MediaFacts, Reader};
use crate::convert::{Capabilities, Choice, Kind, Quality};
use crate::engine::mpv::MpvLib;
use crate::media::formats::is_accepted_media_file;
use crate::speech::events::EventQueue;

/// What the session shares with its threads.
pub(super) struct Shared {
    pub(super) events: Arc<EventQueue<Event>>,
    pub(super) tools: Arc<Tools>,
    pub(super) inbox: Mutex<Inbox>,
}

/// What the threads have for the session, and the files still to be read.
#[derive(Default)]
pub(super) struct Inbox {
    pub(super) capabilities: Option<Capabilities>,
    pub(super) scans: Vec<Scan>,
    /// The folders resolved, each with the name it was asked by.
    pub(super) resolved: Vec<(PathBuf, PathBuf)>,
    /// The destination folders asked about, each with whether it can be written.
    pub(super) checked: Vec<((PathBuf, bool), bool)>,
    /// What was found in a file; nothing when it could not be read.
    pub(super) read: Vec<(u64, Option<MediaFacts>)>,
    pub(super) unread: VecDeque<(u64, PathBuf, Kind)>,
    /// Ends the thread that reads them, while there is one.
    pub(super) looking: Option<Arc<AtomicBool>>,
}

/// The files of the folders asked for at once.
pub(super) struct Scan {
    pub(super) list: u64,
    pub(super) files: Vec<(PathBuf, Kind, OsString)>,
}

impl Shared {
    pub(super) fn new(tools: Tools) -> Shared {
        Shared {
            events: EventQueue::new(),
            tools: Arc::new(tools),
            inbox: Mutex::default(),
        }
    }

    /// Call it with no lock held: it runs the application's waker.
    pub(super) fn wake(&self) {
        self.events.push(Event::Changed);
    }
}

#[cfg(test)]
thread_local! {
    /// Makes [`spawn`] fail on this thread, as a system out of threads would.
    pub(super) static NO_THREADS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the thread started.
pub(super) fn spawn(name: &str, body: impl FnOnce() + Send + 'static) -> bool {
    #[cfg(test)]
    if NO_THREADS.get() {
        return false;
    }
    let started = thread::Builder::new().name(name.into()).spawn(body);
    if let Err(e) = &started {
        log::error!("convert: cannot start a thread: {e}");
    }
    started.is_ok()
}

/// The folders by the volume their name starts with: one thread asks about each, so that a disk
/// that does not answer holds up only its own.
fn by_volume<T>(folders: Vec<T>, path: impl Fn(&T) -> &Path) -> Vec<Vec<T>> {
    let mut volumes: HashMap<PathBuf, Vec<T>> = HashMap::new();
    for folder in folders {
        let volume = path(&folder)
            .components()
            .take_while(|part| matches!(part, Component::Prefix(_) | Component::RootDir))
            .collect();
        volumes.entry(volume).or_default().push(folder);
    }
    volumes.into_values().collect()
}

/// Resolves `folders`, so that a file reached by two names is found to be one; the application is
/// woken again after `patience` while some have not answered. Returns those no thread could be
/// had for.
pub(super) fn resolve(
    shared: &Arc<Shared>,
    writer: &Arc<dyn Writer>,
    folders: Vec<PathBuf>,
    patience: Duration,
) -> Vec<PathBuf> {
    let mut unasked = Vec::new();
    for volume in by_volume(folders, |folder| folder) {
        let (shared, writer) = (Arc::clone(shared), Arc::clone(writer));
        let theirs = volume.clone();
        let started = spawn("convert paths", move || {
            // Dropped when this thread ends, which ends the wait.
            let (_alive, ended) = channel::<()>();
            let late = Arc::clone(&shared);
            spawn("convert patience", move || {
                if ended.recv_timeout(patience) == Err(RecvTimeoutError::Timeout) {
                    late.wake();
                }
            });
            for folder in theirs {
                let real = writer.resolve(&folder);
                lock(&shared.inbox).resolved.push((folder, real));
                shared.wake();
            }
        });
        if !started {
            unasked.extend(volume);
        }
    }
    unasked
}

/// Asks whether new files can go into `folders`. Returns those no thread could be had for.
pub(super) fn check(
    shared: &Arc<Shared>,
    writer: &Arc<dyn Writer>,
    folders: Vec<(PathBuf, bool)>,
) -> Vec<(PathBuf, bool)> {
    let mut unasked = Vec::new();
    for volume in by_volume(folders, |(folder, _)| folder) {
        let (shared, writer) = (Arc::clone(shared), Arc::clone(writer));
        let theirs = volume.clone();
        let started = spawn("convert destination", move || {
            for (folder, chosen) in theirs {
                let writable = writer.can_write(&folder, chosen);
                lock(&shared.inbox)
                    .checked
                    .push(((folder, chosen), writable));
                shared.wake();
            }
        });
        if !started {
            unasked.extend(volume);
        }
    }
    unasked
}

/// Starts the thread that reads the headers of the unread files, when there are some and none is
/// at it.
pub(super) fn look(shared: &Arc<Shared>) {
    let Some(mpv) = shared.tools.mpv.clone() else {
        return;
    };
    let mut inbox = lock(&shared.inbox);
    if inbox.looking.is_some() || inbox.unread.is_empty() || inbox.capabilities.is_none() {
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    inbox.looking = Some(Arc::clone(&stop));
    drop(inbox);
    let theirs = Arc::clone(shared);
    if !spawn("convert headers", move || {
        read_headers(&theirs, &mpv, &stop)
    }) {
        lock(&shared.inbox).looking = None;
    }
}

fn read_headers(shared: &Shared, mpv: &Arc<MpvLib>, stop: &AtomicBool) {
    priority::lower_thread();
    let mut reader = Reader::new(mpv).ok();
    loop {
        let ((id, path, kind), capabilities, reader) = {
            let mut inbox = lock(&shared.inbox);
            // Looked at under the lock that whoever stops this thread holds.
            if stop.load(Ordering::SeqCst) {
                return;
            }
            let next = inbox.unread.pop_front();
            match (next, inbox.capabilities.clone(), reader.as_mut()) {
                (Some(next), Some(capabilities), Some(reader)) => (next, capabilities, reader),
                _ => {
                    inbox.looking = None;
                    return;
                }
            }
        };
        // Nothing can be made of it, so nothing is lost.
        if capabilities.formats(kind).is_empty() {
            continue;
        }
        let facts = match reader.media(&path, stop) {
            Ok(facts) => Some(facts),
            // Cut short, so to be read again.
            Err(_) if stop.load(Ordering::SeqCst) => return,
            Err(_) => None,
        };
        // Only a file that may lose something changes what is shown.
        let news = facts
            .as_ref()
            .is_some_and(|facts| may_lose(facts, kind, &capabilities));
        lock(&shared.inbox).read.push((id, facts));
        if news {
            shared.wake();
        }
    }
}

/// Whether some choice offered for the file loses something of it.
fn may_lose(facts: &MediaFacts, kind: Kind, capabilities: &Capabilities) -> bool {
    capabilities.formats(kind).into_iter().any(|format| {
        [Quality::High, Quality::Medium, Quality::Small]
            .into_iter()
            .any(|quality| {
                let choice = Choice { format, quality };
                matches!(plan_media(facts, choice, capabilities),
                    Plan::Work(work) if !work.lost.is_empty())
            })
    })
}

/// The files of `dir` that are of one of `kinds`, or all that can be converted when it has none
/// of those; by name.
pub(super) fn scan(dir: &Path, kinds: &[Kind]) -> Vec<(PathBuf, Kind, OsString)> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            log::warn!("convert: cannot list a folder: {e}");
            return Vec::new();
        }
    };
    let canonical = canonical(dir);
    let mut files: Vec<_> = entries
        .flatten()
        .filter(|entry| !is_hidden(entry))
        .filter_map(|entry| {
            let path = entry.path();
            let kind = convertible(&path)?;
            (path.is_file() && is_accepted_media_file(&path)).then(|| {
                let key = key(&canonical, &path);
                (path, kind, key)
            })
        })
        .collect();
    if files.iter().any(|(_, kind, _)| kinds.contains(kind)) {
        files.retain(|(_, kind, _)| kinds.contains(kind));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

/// A name starting with a dot, or what the system marks as hidden or its own.
fn is_hidden(entry: &fs::DirEntry) -> bool {
    if entry.file_name().as_encoded_bytes().starts_with(b".") {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_HIDDEN and FILE_ATTRIBUTE_SYSTEM.
        entry
            .metadata()
            .is_ok_and(|m| m.file_attributes() & 0x6 != 0)
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        // UF_HIDDEN.
        entry.metadata().is_ok_and(|m| m.st_flags() & 0x8000 != 0)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    false
}
