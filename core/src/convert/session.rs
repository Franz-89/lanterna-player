//! What the panel shows and does: the list of files, what was chosen, where the new files go and
//! the batch. It lives while the panel is open or closed.
//!
//! No method waits for the work: folders are listed, headers read and `ffmpeg` asked on other
//! threads. They wake the application, which calls [`Session::poll`]. The calls left here that
//! touch a disk ask about folders only, once each.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use super::batch::{Batch, Event, Ffmpeg, Progress, Summary, Tools, Writer};
use super::plan::{Loss, Plan, Task, plan_media};
use super::read::{Reader, is_address};
use super::{Capabilities, Choice, Choices, Destination, Failure, Format, Kind, Limits, Quality};
use crate::common::priority;
use crate::common::util::{canonical_media_path, folder, is_writable, lock};
use crate::engine::mpv::MpvLib;
use crate::media::formats::{MediaKind, is_accepted_media_file, kind_of_path};
use crate::speech::events::EventQueue;

#[cfg(test)]
mod tests;

/// What each format would lose of one file.
type Losses = Vec<(Format, Vec<Loss>)>;

/// The order of the groups.
const KINDS: [Kind; 3] = [Kind::Audio, Kind::Picture, Kind::Video];

/// What [`Session::add`] did with the paths. Those already listed are in neither count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Added {
    pub new: usize,
    /// Addresses, and files of a kind that is never converted.
    pub refused: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    Started,
    AlreadyRunning,
    /// The new files cannot all go beside their originals: a folder is to be chosen.
    NeedsFolder,
    /// There is nothing to start: [`View::can_start`] was false.
    Empty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    Finished { made: usize, failed: usize },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Choosing,
    Running(Progress),
    Done(Summary),
}

/// What the panel draws.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub phase: Phase,
    /// One for each kind of file in the list.
    pub groups: Vec<Group>,
    pub destination: Destination,
    /// What the new files will not have, as far as it is known.
    pub warnings: Vec<Warning>,
    pub can_start: bool,
    /// What this build can write is known: before that no group has a format.
    pub ready: bool,
    /// The batch could not write beside some originals: with another destination, those files go
    /// back to be converted.
    pub needs_folder: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub kind: Kind,
    pub count: usize,
    pub formats: Vec<Format>,
    pub choice: Choice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Warning {
    pub loss: Loss,
    pub files: usize,
}

/// What the settings keep.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Saved {
    pub choices: Choices,
    /// `None` when the new files go beside their originals.
    pub folder: Option<PathBuf>,
}

pub struct Session {
    shared: Arc<Shared>,
    writer: Arc<dyn Writer>,
    limits: Limits,
    saved: Saved,
    /// In the order they were added, so with growing `id`.
    files: Vec<Entry>,
    /// What makes each listed file the same as another path.
    keys: HashSet<OsString>,
    next_id: u64,
    /// Grows with each [`Session::clear`], so that a folder asked for before it adds nothing.
    list: u64,
    /// Folders still being listed.
    scanning: usize,
    state: State,
    capabilities: Option<Capabilities>,
    /// Folders nothing could be written into.
    blocked: HashSet<PathBuf>,
}

enum State {
    Choosing,
    Running(Batch),
    Done {
        summary: Summary,
        /// The originals that wait for another destination.
        unwritten: HashSet<PathBuf>,
    },
}

struct Entry {
    id: u64,
    path: PathBuf,
    key: OsString,
    kind: Kind,
    /// What each format offered would lose, once the file has been read.
    lost: Option<Losses>,
}

/// What the session shares with its threads.
struct Shared {
    events: Arc<EventQueue<Event>>,
    tools: Arc<Tools>,
    inbox: Mutex<Inbox>,
}

/// What the threads have for the session, and the files still to be read.
#[derive(Default)]
struct Inbox {
    capabilities: Option<Capabilities>,
    scans: Vec<Scan>,
    read: Vec<(u64, Losses)>,
    unread: VecDeque<(u64, PathBuf, Kind)>,
    /// Ends the thread that reads them, while there is one.
    looking: Option<Arc<AtomicBool>>,
}

/// The files of one folder.
struct Scan {
    list: u64,
    files: Vec<(PathBuf, Kind, OsString)>,
}

impl Session {
    pub fn new(tools: Tools, saved: Saved) -> Session {
        let writer = Arc::new(Ffmpeg(tools.ffmpeg.clone()));
        Session::new_with(writer, Limits::of_this_computer(), tools, saved)
    }

    pub(crate) fn new_with(
        writer: Arc<dyn Writer>,
        limits: Limits,
        tools: Tools,
        saved: Saved,
    ) -> Session {
        let shared = Arc::new(Shared {
            events: EventQueue::new(),
            tools: Arc::new(tools),
            inbox: Mutex::default(),
        });
        let asked = (Arc::clone(&shared), Arc::clone(&writer));
        spawn("convert probe", move || {
            let (shared, writer) = asked;
            // Without `ffmpeg` nothing is offered.
            let capabilities = writer.capabilities().unwrap_or_default();
            lock(&shared.inbox).capabilities = Some(capabilities);
            look(&shared);
            shared.wake();
        });
        Session {
            shared,
            writer,
            limits,
            saved,
            files: Vec::new(),
            keys: HashSet::new(),
            next_id: 0,
            list: 0,
            scanning: 0,
            state: State::Choosing,
            capabilities: None,
            blocked: HashSet::new(),
        }
    }

    /// Calls `waker`, from any thread, when [`Session::poll`] has something to take in. It must
    /// not call the session inside the call.
    pub fn set_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        self.shared.events.set_waker(waker);
    }

    /// Lists the files at `paths`, unless a batch is running. After the end of one they make a
    /// new list.
    pub fn add(&mut self, paths: &[PathBuf]) -> Added {
        let mut added = Added::default();
        if self.running() {
            return added;
        }
        self.leave_done();
        let mut folders = HashMap::new();
        for path in paths {
            let Some(kind) = convertible(path).filter(|_| !is_address(path)) else {
                added.refused += 1;
                continue;
            };
            let parent = folders
                .entry(folder(path))
                .or_insert_with_key(|parent| canonical(parent));
            let key = key(parent, path);
            added.new += usize::from(self.list_file(path.clone(), kind, key));
        }
        look(&self.shared);
        added
    }

    /// Lists, once they are found, the files of `folder` whose kind is already in the list, or of
    /// every kind when the list is empty. Subfolders are not entered.
    pub fn add_folder(&mut self, folder: &Path) {
        if self.running() || is_address(folder) {
            return;
        }
        self.leave_done();
        let kinds: Vec<Kind> = KINDS
            .into_iter()
            .filter(|&kind| self.files.is_empty() || self.count(kind) > 0)
            .collect();
        let (shared, list, folder) = (Arc::clone(&self.shared), self.list, folder.to_path_buf());
        self.scanning += 1;
        spawn("convert folder", move || {
            let files = scan(&folder, &kinds);
            lock(&shared.inbox).scans.push(Scan { list, files });
            shared.wake();
        });
    }

    /// Empties the list, unless a batch is running.
    pub fn clear(&mut self) {
        if self.running() {
            return;
        }
        self.stop_looking();
        self.files.clear();
        self.keys.clear();
        self.blocked.clear();
        self.list += 1;
        self.scanning = 0;
        self.state = State::Choosing;
    }

    /// What the files of `kind` become, when that format is offered.
    pub fn choose(&mut self, kind: Kind, format: Format) {
        if !self.running() && self.offered(kind).contains(&format) {
            choice_mut(&mut self.saved.choices, kind).format = format;
        }
    }

    pub fn set_quality(&mut self, kind: Kind, quality: Quality) {
        if !self.running() {
            choice_mut(&mut self.saved.choices, kind).quality = quality;
        }
    }

    pub fn set_destination(&mut self, dest: Destination) {
        if self.running() {
            return;
        }
        self.saved.folder = match dest {
            Destination::Beside => None,
            Destination::Folder(folder) => Some(folder),
        };
        // What was made stays, and is not made again.
        if self.saved.folder.is_some()
            && let State::Done { unwritten, .. } = &mut self.state
            && !unwritten.is_empty()
        {
            let unwritten = std::mem::take(unwritten);
            self.files.retain(|file| unwritten.contains(&file.path));
            self.keys = self.files.iter().map(|file| file.key.clone()).collect();
            self.state = State::Choosing;
            self.look_again();
        }
    }

    pub fn start(&mut self) -> Start {
        if self.running() {
            return Start::AlreadyRunning;
        }
        if self.needs_folder() {
            return Start::NeedsFolder;
        }
        if !self.can_start() {
            return Start::Empty;
        }
        if self.saved.folder.is_none() {
            let folders: HashSet<&Path> = self.files.iter().map(|f| folder(&f.path)).collect();
            if folders
                .into_iter()
                .any(|dir| self.blocked.contains(dir) || !is_writable(dir))
            {
                return Start::NeedsFolder;
            }
        }
        self.stop_looking();
        let writer = Arc::new(Known {
            writer: Arc::clone(&self.writer),
            capabilities: self.capabilities.clone().unwrap_or_default(),
        });
        let files = self
            .files
            .iter()
            .map(|file| (file.path.clone(), file.kind))
            .collect();
        let choices = Choices {
            audio: self.choice(Kind::Audio),
            picture: self.choice(Kind::Picture),
            video: self.choice(Kind::Video),
        };
        self.state = State::Running(Batch::start_with(
            writer,
            self.limits,
            files,
            choices,
            self.destination(),
            Arc::clone(&self.shared.tools),
            Arc::clone(&self.shared.events),
        ));
        Start::Started
    }

    /// Stops the batch and returns at once; its end comes through [`Session::poll`].
    pub fn cancel(&mut self) {
        if let State::Running(batch) = &self.state {
            batch.cancel();
        }
    }

    /// Takes in what the other threads have done.
    pub fn poll(&mut self) -> Vec<Notice> {
        let events = self.shared.events.take();
        let (scans, read) = {
            let mut inbox = lock(&self.shared.inbox);
            if self.capabilities.is_none() {
                self.capabilities.clone_from(&inbox.capabilities);
            }
            (
                std::mem::take(&mut inbox.scans),
                std::mem::take(&mut inbox.read),
            )
        };
        for scan in scans {
            if scan.list != self.list {
                continue;
            }
            self.scanning -= 1;
            for (path, kind, key) in scan.files {
                self.list_file(path, kind, key);
            }
            look(&self.shared);
        }
        for (id, lost) in read {
            if let Ok(at) = self.files.binary_search_by_key(&id, |file| file.id) {
                self.files[at].lost = Some(lost);
            }
        }
        let mut notices = Vec::new();
        for event in events {
            if let Event::Finished(summary) = event {
                notices.push(Notice::Finished {
                    made: summary.made.len(),
                    failed: summary.failed.len(),
                });
                self.finish(summary);
            }
        }
        notices
    }

    pub fn view(&self) -> View {
        let phase = match &self.state {
            State::Choosing => Phase::Choosing,
            State::Running(batch) => Phase::Running(batch.progress()),
            State::Done { summary, .. } => Phase::Done(summary.clone()),
        };
        let groups = KINDS
            .into_iter()
            .filter_map(|kind| {
                let count = self.count(kind);
                (count > 0).then(|| Group {
                    kind,
                    count,
                    formats: self.offered(kind),
                    choice: self.choice(kind),
                })
            })
            .collect();
        View {
            phase,
            groups,
            destination: self.destination(),
            warnings: self.warnings(),
            can_start: self.can_start(),
            ready: self.capabilities.is_some(),
            needs_folder: self.needs_folder(),
        }
    }

    pub fn saved(&self) -> Saved {
        self.saved.clone()
    }

    /// Whether a batch is under way, or has ended and [`Session::poll`] has not said so.
    pub fn running(&self) -> bool {
        matches!(self.state, State::Running(_))
    }

    fn finish(&mut self, summary: Summary) {
        let mut unwritten = HashSet::new();
        if self.saved.folder.is_none() {
            // A folder that took no file cannot be written; one that took some can.
            let written: HashSet<&Path> = summary.made.iter().map(|made| folder(made)).collect();
            for (source, failure) in &summary.failed {
                if *failure == Failure::CannotWrite && !written.contains(folder(source)) {
                    self.blocked.insert(folder(source).to_path_buf());
                    unwritten.insert(source.clone());
                }
            }
        }
        self.state = State::Done { summary, unwritten };
    }

    /// A list that was converted gives way to the next.
    fn leave_done(&mut self) {
        if matches!(self.state, State::Done { .. }) {
            self.clear();
        }
    }

    /// Whether the file was not already listed.
    fn list_file(&mut self, path: PathBuf, kind: Kind, key: OsString) -> bool {
        if !self.keys.insert(key.clone()) {
            return false;
        }
        let id = self.next_id;
        self.next_id += 1;
        lock(&self.shared.inbox)
            .unread
            .push_back((id, path.clone(), kind));
        self.files.push(Entry {
            id,
            path,
            key,
            kind,
            lost: None,
        });
        true
    }

    fn stop_looking(&self) {
        let mut inbox = lock(&self.shared.inbox);
        inbox.unread.clear();
        if let Some(stop) = inbox.looking.take() {
            stop.store(true, Ordering::SeqCst);
        }
    }

    /// Reads the files that were still unread when the looking stopped.
    fn look_again(&self) {
        let unread = self.files.iter().filter(|file| file.lost.is_none());
        lock(&self.shared.inbox)
            .unread
            .extend(unread.map(|file| (file.id, file.path.clone(), file.kind)));
        look(&self.shared);
    }

    fn count(&self, kind: Kind) -> usize {
        self.files.iter().filter(|file| file.kind == kind).count()
    }

    fn offered(&self, kind: Kind) -> Vec<Format> {
        self.capabilities
            .as_ref()
            .map_or_else(Vec::new, |caps| caps.formats(kind))
    }

    /// The choice for `kind`: what was saved, with the first format offered when this build cannot
    /// write the saved one.
    fn choice(&self, kind: Kind) -> Choice {
        let mut choice = match kind {
            Kind::Audio => self.saved.choices.audio,
            Kind::Picture => self.saved.choices.picture,
            Kind::Video => self.saved.choices.video,
        };
        let offered = self.offered(kind);
        if let Some(&first) = offered.first()
            && !offered.contains(&choice.format)
        {
            choice.format = first;
        }
        choice
    }

    fn destination(&self) -> Destination {
        match &self.saved.folder {
            Some(folder) => Destination::Folder(folder.clone()),
            None => Destination::Beside,
        }
    }

    fn can_start(&self) -> bool {
        matches!(self.state, State::Choosing)
            && self.scanning == 0
            && KINDS
                .into_iter()
                .any(|kind| self.count(kind) > 0 && !self.offered(kind).is_empty())
    }

    fn needs_folder(&self) -> bool {
        matches!(&self.state, State::Done { unwritten, .. } if !unwritten.is_empty())
    }

    fn warnings(&self) -> Vec<Warning> {
        let mut warnings: Vec<Warning> = Vec::new();
        if !matches!(self.state, State::Choosing) {
            return warnings;
        }
        let formats = KINDS.map(|kind| (kind, self.choice(kind).format));
        for file in &self.files {
            let Some(lost) = &file.lost else {
                continue;
            };
            let chosen = formats.iter().find(|(kind, _)| *kind == file.kind);
            let losses = lost
                .iter()
                .filter(|(format, _)| chosen.is_some_and(|(_, chosen)| chosen == format))
                .flat_map(|(_, losses)| losses);
            for &loss in losses {
                match warnings.iter_mut().find(|warning| warning.loss == loss) {
                    Some(warning) => warning.files += 1,
                    None => warnings.push(Warning { loss, files: 1 }),
                }
            }
        }
        warnings
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // The application is not woken for a session that is gone.
        self.shared.events.set_waker(|| {});
        self.stop_looking();
        // A batch that is running is dropped with the state: cancelled, and waited for briefly.
    }
}

impl Shared {
    /// Call it with no lock held: it runs the application's waker.
    fn wake(&self) {
        self.events.push(Event::Changed);
    }
}

/// The writer of the session, which has already been asked what it can write.
struct Known {
    writer: Arc<dyn Writer>,
    capabilities: Capabilities,
}

impl Writer for Known {
    fn capabilities(&self) -> Result<Capabilities, Failure> {
        Ok(self.capabilities.clone())
    }

    fn write(
        &self,
        task: &Task,
        source: &Path,
        output: &Path,
        cancel: &AtomicBool,
        on_time: &(dyn Fn(f64) + Sync),
    ) -> Result<(), Failure> {
        self.writer.write(task, source, output, cancel, on_time)
    }

    fn free_space(&self, dir: &Path) -> Option<u64> {
        self.writer.free_space(dir)
    }
}

fn spawn(name: &str, body: impl FnOnce() + Send + 'static) {
    if let Err(e) = thread::Builder::new().name(name.into()).spawn(body) {
        log::error!("convert: cannot start a thread: {e}");
    }
}

/// Starts the thread that reads the headers of the unread files, when there are some and none is
/// at it.
fn look(shared: &Arc<Shared>) {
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
    let shared = Arc::clone(shared);
    spawn("convert headers", move || {
        read_headers(&shared, &mpv, &stop)
    });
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
        let formats = capabilities.formats(kind);
        if formats.is_empty() {
            continue;
        }
        let Ok(facts) = reader.media(&path, stop) else {
            continue;
        };
        let lost: Vec<_> = formats
            .into_iter()
            .filter_map(|format| {
                let choice = Choice {
                    format,
                    quality: Quality::default(),
                };
                match plan_media(&facts, choice, &capabilities) {
                    Plan::Work(work) if !work.lost.is_empty() => Some((format, work.lost)),
                    _ => None,
                }
            })
            .collect();
        if !lost.is_empty() {
            lock(&shared.inbox).read.push((id, lost));
            shared.wake();
        }
    }
}

/// The kind of a file that can be converted.
fn convertible(path: &Path) -> Option<Kind> {
    match kind_of_path(path)? {
        MediaKind::Audio => Some(Kind::Audio),
        MediaKind::Image => Some(Kind::Picture),
        MediaKind::Video => Some(Kind::Video),
        MediaKind::Model => None,
    }
}

fn canonical(folder: &Path) -> PathBuf {
    canonical_media_path(folder)
        .or_else(|_| std::path::absolute(folder))
        .unwrap_or_else(|_| folder.to_path_buf())
}

/// What two paths of one file have in common: the canonical folder and the name. The file itself
/// is not asked about, which would be too slow for a long list.
fn key(folder: &Path, path: &Path) -> OsString {
    let path = folder.join(path.file_name().unwrap_or_default());
    if cfg!(any(windows, target_os = "macos")) {
        path.to_string_lossy().to_lowercase().into()
    } else {
        path.into()
    }
}

/// The files of `dir` that are of one of `kinds`, by name.
fn scan(dir: &Path, kinds: &[Kind]) -> Vec<(PathBuf, Kind, OsString)> {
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
            let kind = convertible(&path).filter(|kind| kinds.contains(kind))?;
            (path.is_file() && is_accepted_media_file(&path)).then(|| {
                let key = key(&canonical, &path);
                (path, kind, key)
            })
        })
        .collect();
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

fn choice_mut(choices: &mut Choices, kind: Kind) -> &mut Choice {
    match kind {
        Kind::Audio => &mut choices.audio,
        Kind::Picture => &mut choices.picture,
        Kind::Video => &mut choices.video,
    }
}
