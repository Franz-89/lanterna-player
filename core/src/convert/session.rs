//! What the panel shows and does: the list of files, what was chosen, where the new files go and
//! the batch. It lives while the panel is open or closed.
//!
//! No method touches a disk or waits for the work: folders are listed and resolved, headers
//! read, the destination checked and `ffmpeg` asked on other threads. They wake the application,
//! which calls [`Session::poll`].

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::batch::{Batch, Event, Ffmpeg, Progress, Summary, Tools, Writer};
use super::plan::{Loss, Plan, Task, plan_media};
use super::read::{MediaFacts, is_address};
use super::{Capabilities, Choice, Choices, Destination, Failure, Format, Kind, Limits, Quality};
use crate::common::util::{canonical_media_path, folder, lock};
use crate::media::formats::{MediaKind, SUBTITLE_EXTENSIONS, kind_of_path};
use crate::media::profile::{BarSet, MediaProfile};

mod reading;
#[cfg(test)]
mod tests;

#[cfg(test)]
use reading::NO_THREADS;
use reading::{Scan, Shared, look, spawn};

/// The order of the groups.
const KINDS: [Kind; 3] = [Kind::Audio, Kind::Picture, Kind::Video];
/// How long Convert waits for a folder to be resolved: one on a disk that does not answer must
/// not hold it.
const PATIENCE: Duration = Duration::from_secs(2);

/// What [`Session::add`] did with the paths. Those already listed are in neither count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Added {
    pub new: usize,
    /// Addresses, and files of a kind that is never converted.
    pub refused: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// The batch runs: said only when no thread could be had to check the destination.
    Started,
    /// The destination is being checked: the batch then starts by itself, or
    /// [`View::needs_folder`] asks for another. A change to the list or the destination, and a
    /// cancel, give it up.
    Checking,
    AlreadyRunning,
    /// The new files cannot all go beside their originals: a folder is to be chosen.
    NeedsFolder,
    /// There is nothing to start: [`View::can_start`] was false.
    Empty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    Finished {
        made: usize,
        failed: usize,
    },
    /// The check of the destination refused it, and the batch did not start.
    CannotWrite,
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
    /// The destination cannot take the new files, as [`Session::start`] or the end of a batch
    /// found: another one is to be chosen.
    pub needs_folder: bool,
    /// A folder is still being listed or, for a moment, resolved, or the destination is being
    /// checked: nothing can be started until then.
    pub scanning: bool,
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
    /// The folders a [`Session::start`] still waits to hear about, with whether each was chosen.
    checking: Option<HashSet<(PathBuf, bool)>>,
    /// The folders a thread is asking about, of this start or of one given up: none is asked
    /// about twice at once.
    checks_out: HashSet<(PathBuf, bool)>,
    /// The folders a thread is resolving, by the name the files were added with.
    resolving: HashMap<PathBuf, Resolving>,
    patience: Duration,
    state: State,
    capabilities: Option<Capabilities>,
    /// Folders of originals nothing could be written into.
    blocked: HashSet<PathBuf>,
    /// The last [`Session::start`] asked for a folder.
    asks: bool,
    /// The list is what opening the panel put there, and nothing was added to it since.
    seeded: bool,
    /// The end of the last batch was there when the panel was closed.
    seen: bool,
    /// What the chosen formats lose, of the files read so far: counted as they arrive and again
    /// when a choice changes, as [`Session::view`] is called at each frame.
    warnings: Vec<Warning>,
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

/// A folder under way of being resolved, and the listed files that wait for it.
struct Resolving {
    since: Instant,
    files: Vec<(u64, PathBuf)>,
}

struct Entry {
    id: u64,
    path: PathBuf,
    key: OsString,
    kind: Kind,
    /// What the reader found, once it has tried: nothing when it could not read the file.
    read: Option<Option<MediaFacts>>,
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
        let shared = Arc::new(Shared::new(tools));
        let asked = (Arc::clone(&shared), Arc::clone(&writer));
        let asking = spawn("convert probe", move || {
            let (shared, writer) = asked;
            // Without `ffmpeg` nothing is offered.
            let capabilities = writer.capabilities().unwrap_or_default();
            lock(&shared.inbox).capabilities = Some(capabilities);
            look(&shared);
            shared.wake();
        });
        // With no thread to ask, nothing is offered.
        let capabilities = (!asking).then(Capabilities::default);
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
            checking: None,
            checks_out: HashSet::new(),
            resolving: HashMap::new(),
            patience: PATIENCE,
            state: State::Choosing,
            capabilities,
            blocked: HashSet::new(),
            asks: false,
            seeded: false,
            seen: false,
            warnings: Vec::new(),
        }
    }

    /// Calls `waker`, from any thread, when [`Session::poll`] has something to take in. It must
    /// only post to the application's loop: it must not call the session, nor wait for that loop,
    /// which may at that moment be waiting for the waker inside the session.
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
        let accepted: Vec<(&PathBuf, Kind)> = paths
            .iter()
            .filter_map(|path| Some(path).zip(convertible(path).filter(|_| !is_address(path))))
            .collect();
        added.refused = paths.len() - accepted.len();
        if accepted.is_empty() {
            return added;
        }
        self.leave_done();
        self.seeded = false;
        self.checking = None;
        let mut folders = HashMap::new();
        let mut listed: HashMap<PathBuf, Vec<(u64, PathBuf)>> = HashMap::new();
        for (path, kind) in accepted {
            // By the name of the folder, until it is resolved.
            let parent = folders.entry(folder(path)).or_insert_with_key(|parent| {
                std::path::absolute(parent).unwrap_or_else(|_| parent.to_path_buf())
            });
            let key = key(parent, path);
            if self.list_file(path.clone(), kind, key) {
                let file = (self.next_id - 1, path.clone());
                listed.entry(parent.clone()).or_default().push(file);
                added.new += 1;
            }
        }
        self.resolve(listed);
        look(&self.shared);
        added
    }

    /// Has the folders of the files just listed resolved, those not already under way.
    fn resolve(&mut self, listed: HashMap<PathBuf, Vec<(u64, PathBuf)>>) {
        let mut new = Vec::new();
        for (named, files) in listed {
            let waiting = self.resolving.entry(named).or_insert_with_key(|named| {
                new.push(named.clone());
                Resolving {
                    since: Instant::now(),
                    files: Vec::new(),
                }
            });
            waiting.files.extend(files);
        }
        for named in reading::resolve(&self.shared, &self.writer, new, self.patience) {
            self.resolving.remove(&named);
        }
    }

    /// Lists, once they are found, the files of `folder` whose kind is already in the list; of
    /// every kind when it holds none of those, or the list is empty. Subfolders are not entered.
    pub fn add_folder(&mut self, folder: &Path) {
        if self.running() || is_address(folder) {
            return;
        }
        self.leave_done();
        self.seeded = false;
        self.checking = None;
        self.list_folders(vec![folder.to_path_buf()]);
    }

    /// Lists the folders among `paths` on another thread. Nothing changes until files are
    /// found.
    fn list_folders(&mut self, paths: Vec<PathBuf>) {
        let done = matches!(self.state, State::Done { .. });
        let kinds: Vec<Kind> = KINDS
            .into_iter()
            .filter(|&kind| !done && self.count(kind) > 0)
            .collect();
        let (shared, list) = (Arc::clone(&self.shared), self.list);
        let listing = spawn("convert folder", move || {
            let files = paths
                .iter()
                .filter(|path| path.is_dir())
                .flat_map(|folder| reading::scan(folder, &kinds))
                .collect();
            lock(&shared.inbox).scans.push(Scan { list, files });
            shared.wake();
        });
        self.scanning += usize::from(listing);
    }

    /// Whether dropping `paths` on the panel would do anything, as far as their names tell: no
    /// disk is asked.
    pub fn takes(&self, paths: &[PathBuf]) -> bool {
        !self.running() && paths.iter().any(|path| !never_converted(path))
    }

    /// What was dropped on the panel: folders are listed as by [`Session::add_folder`], after
    /// the files, so that the kinds dropped beside them decide; the rest goes to [`Session::add`].
    pub fn drop_paths(&mut self, paths: &[PathBuf]) -> Added {
        if self.running() {
            return Added::default();
        }
        let (never, others): (Vec<PathBuf>, Vec<PathBuf>) = paths
            .iter()
            .cloned()
            .partition(|path| never_converted(path));
        // A path with no kind of its own may be a folder, which only the disk can tell.
        let (files, others): (Vec<PathBuf>, Vec<PathBuf>) = others
            .into_iter()
            .partition(|path| convertible(path).is_some());
        let mut added = self.add(&files);
        added.refused += never.len();
        if !others.is_empty() {
            self.list_folders(others);
        }
        added
    }

    /// The panel is shown; `current` is the open file, if any. A new list starts with it: the
    /// first one, one the user added nothing to, and the one after a batch whose end was seen.
    /// A batch under way or being checked, and files that wait for a folder, stay.
    pub fn panel_opened(&mut self, current: Option<&Path>) {
        let new = match &self.state {
            State::Running(_) => false,
            State::Done { unwritten, .. } => {
                self.seen && unwritten.is_empty() && self.scanning == 0
            }
            State::Choosing => {
                !self.asks
                    && self.checking.is_none()
                    && self.scanning == 0
                    && (self.seeded || self.files.is_empty())
            }
        };
        if !new {
            return;
        }
        let listed = matches!(self.state, State::Choosing)
            && matches!(&self.files[..], [file] if Some(file.path.as_path()) == current);
        if listed {
            return;
        }
        self.clear();
        if let Some(current) = current {
            self.seeded = self.add(&[current.to_path_buf()]).new > 0;
        }
    }

    pub fn panel_closed(&mut self) {
        self.seen = matches!(self.state, State::Done { .. });
    }

    /// Empties the list, unless a batch is running.
    pub fn clear(&mut self) {
        if self.running() {
            return;
        }
        self.list += 1;
        self.scanning = 0;
        self.empty();
    }

    /// Empties the list without giving up the folders being listed for it.
    fn empty(&mut self) {
        self.stop_looking();
        self.files.clear();
        self.keys.clear();
        self.blocked.clear();
        self.checking = None;
        // Their threads are still out, and are not doubled.
        for waiting in self.resolving.values_mut() {
            waiting.files.clear();
        }
        self.state = State::Choosing;
        self.asks = false;
        self.seeded = false;
        self.warnings.clear();
    }

    /// What the files of `kind` become, when that format is offered.
    pub fn choose(&mut self, kind: Kind, format: Format) {
        if !self.running() && self.offered(kind).contains(&format) {
            choice_mut(&mut self.saved.choices, kind).format = format;
            self.recount();
        }
    }

    pub fn set_quality(&mut self, kind: Kind, quality: Quality) {
        if !self.running() {
            choice_mut(&mut self.saved.choices, kind).quality = quality;
            self.recount();
        }
    }

    pub fn set_destination(&mut self, dest: Destination) {
        if self.running() {
            return;
        }
        let chosen = match dest {
            Destination::Beside => None,
            Destination::Folder(folder) => Some(folder),
        };
        let before = std::mem::replace(&mut self.saved.folder, chosen);
        self.asks = false;
        self.checking = None;
        // What was made stays, and is not made again. Beside the originals is no other
        // destination for those that could not be written there.
        if (before.is_some() || self.saved.folder.is_some())
            && let State::Done { unwritten, .. } = &mut self.state
            && !unwritten.is_empty()
        {
            let unwritten = std::mem::take(unwritten);
            self.files.retain(|file| unwritten.contains(&file.path));
            self.keys = self.files.iter().map(|file| file.key.clone()).collect();
            self.state = State::Choosing;
            self.look_again();
            self.recount();
        }
    }

    pub fn start(&mut self) -> Start {
        if self.running() {
            return Start::AlreadyRunning;
        }
        if self.checking.is_some() {
            return Start::Checking;
        }
        self.asks = false;
        // The end of the last batch already asks.
        if self.needs_folder() {
            return Start::NeedsFolder;
        }
        if !self.can_start() {
            return Start::Empty;
        }
        let folders: HashSet<(PathBuf, bool)> = match &self.saved.folder {
            Some(chosen) => HashSet::from([(chosen.clone(), true)]),
            None => self
                .files
                .iter()
                .map(|f| (folder(&f.path).to_path_buf(), false))
                .collect(),
        };
        if folders
            .iter()
            .any(|(dir, chosen)| !chosen && self.blocked.contains(dir))
        {
            self.asks = true;
            return Start::NeedsFolder;
        }
        let new: Vec<_> = folders.difference(&self.checks_out).cloned().collect();
        self.checks_out.extend(new.iter().cloned());
        let unasked = reading::check(&self.shared, &self.writer, new);
        if unasked.is_empty() {
            self.checking = Some(folders);
            return Start::Checking;
        }
        for folder in unasked {
            self.checks_out.remove(&folder);
        }
        // The batch says it itself when it cannot write.
        self.begin();
        Start::Started
    }

    fn begin(&mut self) {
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
        let choices = self.choices();
        self.state = State::Running(Batch::start_with(
            writer,
            self.limits,
            files,
            choices,
            self.destination(),
            Arc::clone(&self.shared.tools),
            Arc::clone(&self.shared.events),
        ));
    }

    /// Stops the batch and returns at once; its end comes through [`Session::poll`]. A batch
    /// that is still being checked never starts.
    pub fn cancel(&mut self) {
        self.checking = None;
        if let State::Running(batch) = &self.state {
            batch.cancel();
        }
    }

    /// Takes in what the other threads have done.
    pub fn poll(&mut self) -> Vec<Notice> {
        let events = self.shared.events.take();
        let (arrived, scans, resolved, checked) = {
            let mut inbox = lock(&self.shared.inbox);
            let arrived = self.capabilities.is_none() && inbox.capabilities.is_some();
            if arrived {
                self.capabilities.clone_from(&inbox.capabilities);
            }
            (
                arrived,
                std::mem::take(&mut inbox.scans),
                std::mem::take(&mut inbox.resolved),
                std::mem::take(&mut inbox.checked),
            )
        };
        // A header may have been taken in before it was known what the formats lose.
        if arrived {
            self.recount();
        }
        for scan in scans {
            if scan.list != self.list {
                continue;
            }
            self.scanning -= 1;
            if scan.files.is_empty() {
                continue;
            }
            if matches!(self.state, State::Done { .. }) {
                self.empty();
            }
            let mut new = false;
            for (path, kind, key) in scan.files {
                new |= self.list_file(path, kind, key);
            }
            if new {
                self.seeded = false;
                self.checking = None;
                look(&self.shared);
            }
        }
        for (named, real) in resolved {
            if let Some(waited) = self.resolving.remove(&named) {
                self.rekey(waited.files, &real);
            }
        }
        let mut notices = Vec::new();
        for (asked, writable) in checked {
            self.checks_out.remove(&asked);
            if let Some(waits) = &mut self.checking
                && waits.remove(&asked)
                && !writable
            {
                self.checking = None;
                self.asks = true;
                notices.push(Notice::CannotWrite);
            }
        }
        // A folder still being listed may bring files whose folders were not asked about.
        if self.scanning == 0 && self.checking.as_ref().is_some_and(HashSet::is_empty) {
            self.checking = None;
            self.begin();
        }
        self.take_read();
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
            warnings: match self.state {
                State::Choosing => self.warnings.clone(),
                State::Running(_) | State::Done { .. } => Vec::new(),
            },
            can_start: self.can_start(),
            ready: self.capabilities.is_some(),
            needs_folder: self.needs_folder(),
            scanning: self.waiting(),
        }
    }

    pub fn saved(&self) -> Saved {
        self.saved.clone()
    }

    /// Whether a batch is under way, or has ended and [`Session::poll`] has not said so.
    pub fn running(&self) -> bool {
        matches!(self.state, State::Running(_))
    }

    /// Whether a batch is under way or about to start: closing the application would stop it.
    pub fn busy(&self) -> bool {
        self.running() || self.checking.is_some()
    }

    /// What [`View::scanning`] says.
    fn waiting(&self) -> bool {
        self.scanning > 0
            || self.checking.is_some()
            || self
                .resolving
                .values()
                .any(|folder| !folder.files.is_empty() && folder.since.elapsed() < self.patience)
    }

    fn finish(&mut self, summary: Summary) {
        self.seen = false;
        // A retry would leave out the files that a cancel or a full disk never let start.
        let whole = !summary.cancelled
            && summary.left == 0
            && !summary.failed.iter().any(|(_, f)| *f == Failure::DiskFull);
        let mut unwritten = HashSet::new();
        match &self.saved.folder {
            None => {
                // A folder that took no file cannot be written; one that took some can.
                let written: HashSet<&Path> =
                    summary.made.iter().map(|made| folder(made)).collect();
                for (source, failure) in &summary.failed {
                    if *failure == Failure::CannotWrite && !written.contains(folder(source)) {
                        self.blocked.insert(folder(source).to_path_buf());
                        if whole {
                            unwritten.insert(source.clone());
                        }
                    }
                }
            }
            Some(_) if whole && summary.made.is_empty() => {
                // A folder that is gone fails its files in other words.
                let gone = summary.folder_gone;
                unwritten = summary
                    .failed
                    .iter()
                    .filter(|(_, failure)| gone || *failure == Failure::CannotWrite)
                    .map(|(source, _)| source.clone())
                    .collect();
            }
            Some(_) => {}
        }
        self.state = State::Done { summary, unwritten };
    }

    /// A list that was converted gives way to the next.
    fn leave_done(&mut self) {
        if matches!(self.state, State::Done { .. }) {
            self.clear();
        }
    }

    /// Names `files` by the resolved name of their folder, `real`, and drops those that turn out
    /// to be listed already. A batch under way has its own list: the change is for the next.
    fn rekey(&mut self, files: Vec<(u64, PathBuf)>, real: &Path) {
        let mut dropped = false;
        for (id, path) in files {
            let Ok(at) = self.files.binary_search_by_key(&id, |file| file.id) else {
                continue;
            };
            let key = key(real, &path);
            if self.files[at].key == key {
                continue;
            }
            self.keys.remove(&self.files[at].key);
            if self.keys.insert(key.clone()) {
                self.files[at].key = key;
            } else {
                self.files.remove(at);
                dropped = true;
            }
        }
        if dropped {
            self.recount();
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
            read: None,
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
    fn look_again(&mut self) {
        self.take_read();
        let unread = self.files.iter().filter(|file| file.read.is_none());
        lock(&self.shared.inbox)
            .unread
            .extend(unread.map(|file| (file.id, file.path.clone(), file.kind)));
        look(&self.shared);
    }

    /// Keeps what the reader has found and counts what those files lose.
    fn take_read(&mut self) {
        let read = std::mem::take(&mut lock(&self.shared.inbox).read);
        let choices = self.choices();
        for (id, facts) in read {
            // A file that is no longer listed has none. One that was being read when the looking
            // stopped and started again is read twice, and counted once.
            if let Ok(at) = self.files.binary_search_by_key(&id, |file| file.id)
                && self.files[at].read.is_none()
            {
                self.files[at].read = Some(facts);
                count_losses(
                    &mut self.warnings,
                    &self.files[at],
                    &choices,
                    self.capabilities.as_ref(),
                );
            }
        }
    }

    /// Counts the losses again, after a change of choice or of the list. No file is read.
    fn recount(&mut self) {
        self.take_read();
        self.warnings.clear();
        let choices = self.choices();
        for file in &self.files {
            count_losses(
                &mut self.warnings,
                file,
                &choices,
                self.capabilities.as_ref(),
            );
        }
    }

    /// What each kind of file becomes.
    fn choices(&self) -> Choices {
        Choices {
            audio: self.choice(Kind::Audio),
            picture: self.choice(Kind::Picture),
            video: self.choice(Kind::Video),
        }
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
            && !self.waiting()
            && KINDS
                .into_iter()
                .any(|kind| self.count(kind) > 0 && !self.offered(kind).is_empty())
    }

    fn needs_folder(&self) -> bool {
        self.asks || matches!(&self.state, State::Done { unwritten, .. } if !unwritten.is_empty())
    }
}

/// Adds to `warnings` what the chosen format and quality lose of `file`, once it has been read.
fn count_losses(
    warnings: &mut Vec<Warning>,
    file: &Entry,
    choices: &Choices,
    capabilities: Option<&Capabilities>,
) {
    let (Some(Some(facts)), Some(capabilities)) = (&file.read, capabilities) else {
        return;
    };
    let choice = match file.kind {
        Kind::Audio => choices.audio,
        Kind::Picture => choices.picture,
        Kind::Video => choices.video,
    };
    let Plan::Work(work) = plan_media(facts, choice, capabilities) else {
        return;
    };
    for loss in work.lost {
        match warnings.iter_mut().find(|warning| warning.loss == loss) {
            Some(warning) => warning.files += 1,
            None => warnings.push(Warning { loss, files: 1 }),
        }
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

/// Whether files of this kind can be converted.
pub(super) fn converted(kind: MediaKind) -> bool {
    bar_kind(kind).is_some()
}

fn bar_kind(kind: MediaKind) -> Option<Kind> {
    // The bar tells a song, a picture, a video and a 3D model apart.
    match MediaProfile::for_kind(kind).bar {
        BarSet::Compact => Some(Kind::Audio),
        BarSet::Picture => Some(Kind::Picture),
        BarSet::Timeline => Some(Kind::Video),
        BarSet::Model => None,
    }
}

/// Whether the name alone says that `path` is never converted: one of no kind Lanterna knows may
/// be a folder's.
fn never_converted(path: &Path) -> bool {
    is_address(path)
        || kind_of_path(path).is_some_and(|kind| !converted(kind))
        || path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| SUBTITLE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// The kind of a file that can be converted.
fn convertible(path: &Path) -> Option<Kind> {
    bar_kind(kind_of_path(path)?)
}

pub(super) fn canonical(folder: &Path) -> PathBuf {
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

fn choice_mut(choices: &mut Choices, kind: Kind) -> &mut Choice {
    match kind {
        Kind::Audio => &mut choices.audio,
        Kind::Picture => &mut choices.picture,
        Kind::Video => &mut choices.video,
    }
}
