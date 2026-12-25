//! What a session does on other threads: the folders it lists and resolves and the headers it
//! reads, and the inbox they leave their results in.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use super::{canonical, convertible, key};
use crate::common::priority;
use crate::common::util::lock;
use crate::convert::batch::{Event, Tools};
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

/// The most threads that ask about folders at once, for one call.
const ASKERS: usize = 16;

/// Where the answers about some folders are left, each with its folder.
pub(super) type Answers<T> = Arc<Mutex<Vec<(PathBuf, T)>>>;

/// Asks `question` about each of `folders`, on up to [`ASKERS`] threads that take from one queue,
/// so that a folder on a disk that does not answer holds up one of them only. Each answer wakes
/// the application, which is woken again after `limit` while some are missing. Nothing when no
/// thread could be had.
pub(super) fn ask<T: Send + 'static>(
    name: &'static str,
    shared: &Arc<Shared>,
    folders: Vec<PathBuf>,
    limit: Duration,
    question: impl Fn(&Path) -> T + Send + Sync + 'static,
) -> Option<Answers<T>> {
    let answers = Answers::default();
    let threads = folders.len().min(ASKERS);
    let queue = Arc::new(Mutex::new(VecDeque::from(folders)));
    let question = Arc::new(question);
    // Each asker holds a sender: with the last one gone, nothing is waited for.
    let (asking, ended) = channel::<()>();
    let mut started = false;
    for _ in 0..threads {
        let (shared, queue, question) = (
            Arc::clone(shared),
            Arc::clone(&queue),
            Arc::clone(&question),
        );
        let (answers, asking) = (Arc::clone(&answers), asking.clone());
        started |= spawn(name, move || {
            let _asking = asking;
            loop {
                let Some(folder) = lock(&queue).pop_front() else {
                    return;
                };
                let answer = question(&folder);
                lock(&answers).push((folder, answer));
                shared.wake();
            }
        });
    }
    if !started {
        return None;
    }
    drop(asking);
    let late = Arc::clone(shared);
    spawn("convert patience", move || {
        if ended.recv_timeout(limit) == Err(RecvTimeoutError::Timeout) {
            late.wake();
        }
    });
    Some(answers)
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
