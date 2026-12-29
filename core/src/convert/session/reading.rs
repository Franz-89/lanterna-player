//! What a session does on other threads: the folders it lists and resolves and the headers it
//! reads, and the inbox they leave their results in.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::{canonical, convertible, key};
use crate::common::event_queue::EventQueue;
use crate::common::priority;
use crate::common::util::lock;
use crate::convert::batch::{Event, Tools};
use crate::convert::plan::{Facts, Plan, plan_file};
use crate::convert::read::Reader;
use crate::convert::{Capabilities, Choice, Kind, Quality, Size};
use crate::image::export::picture_facts;
use crate::image::{clip_belongs_to, photos_beside};
use crate::media::encoders::EncoderCaps;
use crate::media::formats::is_accepted_media_file;
use crate::video360::insta360;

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
    /// What the graphics card encodes, when an answer has come.
    pub(super) encoders: Option<EncoderCaps>,
    pub(super) scans: Vec<Scan>,
    /// What was found in a file; nothing when it could not be read.
    pub(super) read: Vec<(u64, Option<Facts>)>,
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

/// What the threads of one call of [`ask`] share with who waits for them.
pub(super) struct Asking<T> {
    /// When the last answer came, or the call was made, and the answers not taken yet.
    answers: Mutex<(Instant, Vec<(PathBuf, T)>)>,
    /// Nobody waits any more: no further folder is asked about.
    given_up: AtomicBool,
}

#[cfg(test)]
impl<T> Asking<T> {
    pub(super) fn waiting_to_be_taken(&self) -> usize {
        lock(&self.answers).1.len()
    }
}

/// A call of [`ask`] that is waited for: dropping it gives the call up.
pub(super) struct Call<T> {
    made: Instant,
    asking: Arc<Asking<T>>,
}

impl<T> Call<T> {
    /// The answers that came since the last time, each with its folder.
    pub(super) fn take(&self) -> Vec<(PathBuf, T)> {
        std::mem::take(&mut lock(&self.asking.answers).1)
    }

    /// Whether no answer has come for `quiet`, or the call was made `total` ago.
    pub(super) fn late(&self, quiet: Duration, total: Duration) -> bool {
        self.made.elapsed() >= total || lock(&self.asking.answers).0.elapsed() >= quiet
    }

    #[cfg(test)]
    pub(super) fn watch(&self) -> Arc<Asking<T>> {
        Arc::clone(&self.asking)
    }
}

impl<T> Drop for Call<T> {
    fn drop(&mut self) {
        self.asking.given_up.store(true, Ordering::SeqCst);
    }
}

/// Asks `question` about each of `folders`, on up to [`ASKERS`] threads that take from one queue,
/// so that a folder on a disk that does not answer holds up one of them only. Each answer wakes
/// the application, which is woken again when the call turns [`Call::late`] with `limits` while
/// some are missing. Nothing when no thread could be had.
pub(super) fn ask<T: Send + 'static>(
    name: &'static str,
    shared: &Arc<Shared>,
    folders: Vec<PathBuf>,
    (quiet, total): (Duration, Duration),
    question: impl Fn(&Path) -> T + Send + Sync + 'static,
) -> Option<Call<T>> {
    let made = Instant::now();
    let asking = Arc::new(Asking {
        answers: Mutex::new((made, Vec::new())),
        given_up: AtomicBool::new(false),
    });
    let threads = folders.len().min(ASKERS);
    let queue = Arc::new(Mutex::new(VecDeque::from(folders)));
    let question = Arc::new(question);
    // Each asker says when it has an answer; with the last one gone, nothing is waited for.
    let (answered, answers) = channel::<()>();
    let mut started = false;
    for _ in 0..threads {
        let (shared, queue, question) = (
            Arc::clone(shared),
            Arc::clone(&queue),
            Arc::clone(&question),
        );
        let (asking, answered) = (Arc::clone(&asking), answered.clone());
        started |= spawn(name, move || {
            while !asking.given_up.load(Ordering::SeqCst) {
                let Some(folder) = lock(&queue).pop_front() else {
                    return;
                };
                let answer = question(&folder);
                {
                    let mut left = lock(&asking.answers);
                    left.0 = Instant::now();
                    left.1.push((folder, answer));
                }
                // Nobody listens once the call is late.
                let _ = answered.send(());
                shared.wake();
            }
        });
    }
    if !started {
        return None;
    }
    drop(answered);
    let late = Arc::clone(shared);
    spawn("convert patience", move || {
        loop {
            match answers.recv_timeout(quiet.min(total.saturating_sub(made.elapsed()))) {
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout) => return late.wake(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    Some(Call { made, asking })
}

/// Starts the thread that reads the headers of the unread files, when there are some and none is
/// at it.
pub(super) fn look(shared: &Arc<Shared>) {
    let mut inbox = lock(&shared.inbox);
    if inbox.looking.is_some() || inbox.unread.is_empty() || inbox.capabilities.is_none() {
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    inbox.looking = Some(Arc::clone(&stop));
    drop(inbox);
    let theirs = Arc::clone(shared);
    if !spawn("convert headers", move || read_headers(&theirs, &stop)) {
        lock(&shared.inbox).looking = None;
    }
}

fn read_headers(shared: &Shared, stop: &AtomicBool) {
    priority::lower_thread();
    // Started for the first file of sound or video: pictures need none.
    let mut reader = None;
    loop {
        let ((id, path, kind), capabilities) = {
            let mut inbox = lock(&shared.inbox);
            // Looked at under the lock that whoever stops this thread holds.
            if stop.load(Ordering::SeqCst) {
                return;
            }
            let next = inbox.unread.pop_front();
            match (next, inbox.capabilities.clone()) {
                (Some(next), Some(capabilities)) => (next, capabilities),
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
        let facts = if kind == Kind::Picture {
            picture_facts(&path)
                .ok()
                .map(|facts| Facts::Picture(Arc::new(facts)))
        } else {
            if reader.is_none() {
                let mpv = shared.tools.mpv.as_ref();
                reader = mpv.and_then(|mpv| Reader::new(mpv).ok());
            }
            // Without libmpv it stays unread.
            let Some(reader) = reader.as_mut() else {
                continue;
            };
            match reader.media(&path, stop) {
                Ok(facts) => Some(Facts::Media(Box::new(facts))),
                // Cut short, so to be read again.
                Err(_) if stop.load(Ordering::SeqCst) => return,
                Err(_) => None,
            }
        };
        // Only a file that may lose something changes what is shown, and any video: whether it is
        // copied is said once all are read.
        let ffmpeg = shared.tools.ffmpeg.as_deref();
        let news = kind == Kind::Video
            || facts
                .as_ref()
                .is_some_and(|facts| may_lose(facts, kind, &capabilities, ffmpeg));
        lock(&shared.inbox).read.push((id, facts));
        if news {
            shared.wake();
        }
    }
}

/// Whether some choice offered for the file loses something of it, whichever of its tracks is
/// taken.
fn may_lose(facts: &Facts, kind: Kind, capabilities: &Capabilities, ffmpeg: Option<&Path>) -> bool {
    let tracks = match facts {
        Facts::Media(facts) => facts.audio.as_slice(),
        Facts::Picture(_) => &[],
    };
    capabilities.formats(kind).into_iter().any(|format| {
        [Quality::High, Quality::Medium, Quality::Small]
            .into_iter()
            .any(|quality| {
                let choice = Choice {
                    format,
                    quality,
                    size: Size::Original,
                };
                let loses = |heard| {
                    matches!(plan_file(facts, choice, capabilities, &EncoderCaps::default(), heard, ffmpeg),
                        Plan::Work(work) if !work.lost.is_empty())
                };
                loses(None) || tracks.iter().any(|track| loses(Some(track.ff_index)))
            })
    })
}

/// The files of `dir` that [`folder_files`] gives, by path, each with its key.
pub(super) fn scan(dir: &Path, kinds: &[Kind]) -> Vec<(PathBuf, Kind, OsString)> {
    let found = match folder_files(dir, kinds) {
        Ok(found) => found,
        Err(e) => {
            log::warn!("convert: cannot list a folder: {e}");
            return Vec::new();
        }
    };
    let canonical = canonical(dir);
    let mut files: Vec<_> = found
        .into_iter()
        .map(|(path, kind)| {
            let key = key(&canonical, &path);
            (path, kind, key)
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

/// The files directly in `dir` that are of one of `kinds`, or all that can be converted when it
/// has none of those, in no order: without the hidden ones and the clips of the Live Photos
/// listed.
pub fn folder_files(dir: &Path, kinds: &[Kind]) -> io::Result<Vec<(PathBuf, Kind)>> {
    let mut files: Vec<_> = fs::read_dir(dir)?
        .flatten()
        .filter(|entry| !is_hidden(entry))
        .filter_map(|entry| {
            let path = entry.path();
            let kind = convertible(&path)?;
            // The two files of a camera's pair are one entry, the first one.
            let listed = path.is_file()
                && is_accepted_media_file(&path)
                && insta360::primary_of(&path) == path;
            listed.then_some((path, kind))
        })
        .collect();
    if files.iter().any(|(_, kind)| kinds.contains(kind)) {
        files.retain(|(_, kind)| kinds.contains(kind));
    }
    // The small copy a 360 camera makes of a recording is left out beside the recording.
    let names: HashSet<OsString> = files
        .iter()
        .filter_map(|(path, _)| Some(path.file_name()?.to_ascii_lowercase()))
        .collect();
    files.retain(|(path, _)| {
        !insta360::lrv_original_of(path)
            .and_then(|original| Some(original.file_name()?.to_ascii_lowercase()))
            .is_some_and(|original| names.contains(&original))
    });
    // The clip of a Live Photo goes with its photo, which says it is left behind: it is left out
    // only when the photo is listed too.
    let mut photos: HashMap<OsString, Vec<PathBuf>> = HashMap::new();
    for (path, kind) in &files {
        if *kind == Kind::Picture {
            photos.entry(stem_of(path)).or_default().push(path.clone());
        }
    }
    files.retain(|(path, kind)| {
        *kind != Kind::Video
            || !photos.get(&stem_of(path)).is_some_and(|named| {
                photos_beside(path, named)
                    .iter()
                    .any(|photo| clip_belongs_to(path, photo))
            })
    });
    Ok(files)
}

/// The name of `path` without its extension, in one case, as [`photos_beside`] compares it.
fn stem_of(path: &Path) -> OsString {
    path.file_stem().unwrap_or_default().to_ascii_lowercase()
}

/// A name starting with a dot, or what the system marks as hidden or its own.
pub fn is_hidden(entry: &fs::DirEntry) -> bool {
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
