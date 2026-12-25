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
use std::time::Duration;

use super::batch::{Batch, Chosen, Event, Ffmpeg, Progress, Summary, Tools, Unmade, Writer};
use super::plan::{Facts, Loss, Plan, Task, plan_file};
use super::read::is_address;
use super::{Capabilities, Choice, Choices, Destination, Failure, Format, Kind, Limits, Quality};
use crate::common::util::{canonical_media_path, folder, lock, without_verbatim_prefix};
use crate::image::save::Dropped;
use crate::media::encoders::{EncoderCaps, ProbeCase};
use crate::media::formats::{MediaKind, SUBTITLE_EXTENSIONS, kind_of_path};
use crate::media::profile::{BarSet, MediaProfile};

mod reading;
#[cfg(test)]
mod tests;

#[cfg(test)]
use reading::NO_THREADS;
use reading::{Call, Scan, Shared, look, spawn};

/// The order of the groups.
const KINDS: [Kind; 3] = [Kind::Audio, Kind::Picture, Kind::Video];
/// How long Convert waits for the next folder to be resolved: one on a disk that does not answer
/// must not hold it.
const PATIENCE: Duration = Duration::from_secs(2);
/// How long the check of the destination waits for the next folder to answer before those left
/// count as ones that cannot be written.
const CHECK_LIMIT: Duration = Duration::from_secs(5);
/// How long Convert waits for the folders of one add to be resolved, however many answer.
const RESOLVE_LIMIT: Duration = Duration::from_secs(5);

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
    /// A folder is still being listed or, for a moment, resolved, the graphics card is being asked
    /// what it encodes, or the destination is being checked: nothing can be started until then.
    pub scanning: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub kind: Kind,
    pub count: usize,
    pub formats: Vec<Format>,
    pub choice: Choice,
    /// No format is offered yet: what the graphics card encodes is not known. Only videos wait.
    pub waiting: bool,
    /// How many of its files go into the chosen format without being encoded and without losing
    /// anything; 0 until all are read.
    pub copied: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Warning {
    pub loss: Loss,
    pub files: usize,
}

impl Warning {
    /// Counts one more file with `loss`; `warnings` stay in the order the losses are first met.
    pub(crate) fn count(warnings: &mut Vec<Warning>, loss: Loss) {
        match warnings.iter_mut().find(|warning| warning.loss == loss) {
            Some(warning) => warning.files += 1,
            None => warnings.push(Warning { loss, files: 1 }),
        }
    }
}

/// What the settings keep.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Saved {
    pub choices: Choices,
    /// `None` when the new files go beside their originals.
    pub folder: Option<PathBuf>,
}

/// What says how much of each work may run, when asked.
type LimitsNow = Box<dyn Fn() -> Limits + Send + Sync>;

pub struct Session {
    shared: Arc<Shared>,
    writer: Arc<dyn Writer>,
    /// The limits of a batch, asked when it starts.
    limits: LimitsNow,
    saved: Saved,
    /// The open file, when the track heard of it is known.
    open: Option<Open>,
    /// See [`Session::set_playing`].
    playing: bool,
    /// In the order they were added, so with growing `id`.
    files: Vec<Entry>,
    /// What makes each listed file the same as another path.
    keys: HashSet<OsString>,
    next_id: u64,
    /// Grows with each [`Session::clear`], so that a folder asked for before it adds nothing.
    list: u64,
    /// Folders still being listed.
    scanning: usize,
    /// The check of the destination a [`Session::start`] waits for.
    checking: Option<Check>,
    check_limit: Duration,
    /// The folders being resolved, for each [`Session::add`] that still waits.
    resolving: Vec<Resolving>,
    patience: Duration,
    resolve_limit: Duration,
    state: State,
    capabilities: Option<Capabilities>,
    /// What the graphics card encodes, asked once there is a video.
    encoders: Option<EncoderCaps>,
    asked_encoders: bool,
    /// Set when the session goes: nothing waits for the answer about the card any more.
    gone: Arc<AtomicBool>,
    /// Folders of originals nothing could be written into.
    blocked: HashSet<PathBuf>,
    /// See [`Session::set_lent_folders`].
    lent: fn(&Path) -> bool,
    /// The last [`Session::start`] asked for a folder.
    asks: bool,
    /// The list is what opening the panel put there, and nothing was added to it since.
    seeded: bool,
    /// The end of the last batch was there when the panel was closed.
    seen: bool,
    /// What the chosen formats lose, of the files read so far: counted as they arrive and again
    /// when a choice changes, as [`Session::view`] is called at each frame.
    warnings: Vec<Warning>,
    /// How many of the videos read so far are copied, counted with `warnings`.
    copied: usize,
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

/// The destination folders asked about by one press of Convert. The answers are its own: one
/// given up takes its place with it.
struct Check {
    /// The folders not heard of yet.
    waits: HashSet<PathBuf>,
    call: Call<bool>,
}

/// What the player has open, as [`Session::set_open_file`] was last told.
struct Open {
    /// Its files, as the player names them.
    paths: Vec<PathBuf>,
    /// The stream of the sound track being heard.
    stream: i64,
    /// What makes them the same as a listed file: by the names of their folders, and by the
    /// resolved ones as those come.
    keys: HashSet<OsString>,
    /// The folders not resolved yet, with the files of each.
    waits: HashMap<PathBuf, Vec<PathBuf>>,
    /// The folders asked about last, and what waits for their names; nothing once they are all
    /// resolved, or when no other was in time.
    asked: HashSet<PathBuf>,
    call: Option<Call<PathBuf>>,
}

impl Open {
    fn holds(&self, file: &Entry) -> bool {
        self.paths.contains(&file.path) || self.keys.contains(&file.key)
    }

    /// The folders not resolved yet of the open files that a listed one may be: one not known to
    /// be open that has the name of an open file, case ignored as the system does.
    fn wanted(&self, files: &[Entry]) -> HashSet<PathBuf> {
        if self.waits.is_empty() {
            return HashSet::new();
        }
        let name = |path: &Path| key(Path::new(""), path);
        let names: HashSet<OsString> = files
            .iter()
            .filter(|file| !self.holds(file))
            .map(|file| name(&file.path))
            .collect();
        self.waits
            .iter()
            .filter(|(_, paths)| paths.iter().any(|path| names.contains(&name(path))))
            .map(|(folder, _)| folder.clone())
            .collect()
    }
}

/// The open files `paths`, known by the names of their folders.
fn opened(paths: Vec<PathBuf>, stream: i64) -> Open {
    let mut keys = HashSet::new();
    let mut waits: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    for path in &paths {
        let parent = as_named(folder(path));
        keys.insert(key(&parent, path));
        waits.entry(parent).or_default().push(path.clone());
    }
    Open {
        paths,
        stream,
        keys,
        waits,
        asked: HashSet::new(),
        call: None,
    }
}

/// The folders of the files of one [`Session::add`], under way of being resolved.
struct Resolving {
    /// The files that wait for each folder, by the name they were added with.
    files: HashMap<PathBuf, Vec<(u64, PathBuf)>>,
    call: Call<PathBuf>,
}

struct Entry {
    id: u64,
    path: PathBuf,
    key: OsString,
    kind: Kind,
    /// What the reader found, once it has tried: nothing when it could not read the file.
    read: Option<Option<Facts>>,
}

impl Session {
    pub fn new(tools: Tools, saved: Saved) -> Session {
        let writer = Arc::new(Ffmpeg::new(&tools));
        let limits = Box::new(Limits::of_this_computer);
        Session::new_asking(writer, limits, tools, saved)
    }

    #[cfg(test)]
    pub(crate) fn new_with(
        writer: Arc<dyn Writer>,
        limits: Limits,
        tools: Tools,
        saved: Saved,
    ) -> Session {
        Session::new_asking(writer, Box::new(move || limits), tools, saved)
    }

    fn new_asking(
        writer: Arc<dyn Writer>,
        limits: LimitsNow,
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
            open: None,
            playing: false,
            files: Vec::new(),
            keys: HashSet::new(),
            next_id: 0,
            list: 0,
            scanning: 0,
            checking: None,
            check_limit: CHECK_LIMIT,
            resolving: Vec::new(),
            patience: PATIENCE,
            resolve_limit: RESOLVE_LIMIT,
            state: State::Choosing,
            capabilities,
            encoders: None,
            asked_encoders: false,
            gone: Arc::default(),
            blocked: HashSet::new(),
            lent: |_| false,
            asks: false,
            seeded: false,
            seen: false,
            warnings: Vec::new(),
            copied: 0,
        }
    }

    /// Asks on another thread what the graphics card encodes, once, when the list has a video.
    fn ask_encoders(&mut self) {
        if self.asked_encoders || self.count(Kind::Video) == 0 {
            return;
        }
        self.asked_encoders = true;
        let (shared, writer) = (Arc::clone(&self.shared), Arc::clone(&self.writer));
        let gone = Arc::clone(&self.gone);
        let asking = spawn("convert encoders", move || {
            let encoders = writer.encoders(&gone).unwrap_or_default();
            lock(&shared.inbox).encoders = Some(encoders);
            shared.wake();
        });
        if !asking {
            self.encoders = Some(EncoderCaps::default());
        }
    }

    /// Whether the videos of the list wait to be told what can be done with them.
    fn awaits_encoders(&self) -> bool {
        self.encoders.is_none() && self.count(Kind::Video) > 0
    }

    /// Calls `waker`, from any thread, when [`Session::poll`] has something to take in. It must
    /// only post to the application's loop: it must not call the session, nor wait for that loop,
    /// which may at that moment be waiting for the waker inside the session.
    pub fn set_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        self.shared.events.set_waker(waker);
    }

    /// Folders beside whose files nothing can be written, although the system says it can: what a
    /// sandbox lends to show one file keeps new files to itself. `rule` goes by the path alone.
    pub fn set_lent_folders(&mut self, rule: fn(&Path) -> bool) {
        self.lent = rule;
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
        let mut folders = HashMap::new();
        let accepted: Vec<(&PathBuf, Kind, PathBuf, OsString)> = accepted
            .into_iter()
            .map(|(path, kind)| {
                // By the name of the folder, until it is resolved.
                let parent = folders
                    .entry(folder(path))
                    .or_insert_with_key(|parent| as_named(parent));
                (path, kind, parent.clone(), key(parent, path))
            })
            .collect();
        // By the path it was listed with too: its key may be of another name of the folder.
        let named = self.listed_paths();
        if accepted
            .iter()
            .all(|(path, _, _, key)| named.contains(*path) || self.keys.contains(key))
        {
            return added;
        }
        self.leave_done();
        self.seeded = false;
        self.checking = None;
        let named = self.listed_paths();
        let mut listed: HashMap<PathBuf, Vec<(u64, PathBuf)>> = HashMap::new();
        for (path, kind, parent, key) in accepted {
            if !named.contains(path) && self.list_file(path.clone(), kind, key) {
                let file = (self.next_id - 1, path.clone());
                listed.entry(parent).or_default().push(file);
                added.new += 1;
            }
        }
        self.resolve(listed);
        self.ask_open();
        look(&self.shared);
        added
    }

    /// Has the folders of the files just listed resolved.
    fn resolve(&mut self, files: HashMap<PathBuf, Vec<(u64, PathBuf)>>) {
        if files.is_empty() {
            return;
        }
        if let Some(call) = self.ask_resolved(files.keys().cloned().collect()) {
            self.resolving.push(Resolving { files, call });
        }
    }

    /// Asks the resolved names of `folders`, on other threads.
    fn ask_resolved(&self, folders: Vec<PathBuf>) -> Option<Call<PathBuf>> {
        let writer = Arc::clone(&self.writer);
        reading::ask(
            "convert paths",
            &self.shared,
            folders,
            (self.patience, self.resolve_limit),
            move |folder| writer.resolve(folder),
        )
    }

    /// Takes in the folders resolved; those without an answer in time are forgotten.
    fn take_resolved(&mut self) {
        let mut resolving = std::mem::take(&mut self.resolving);
        let mut renamed = false;
        for waiting in &mut resolving {
            for (named, real) in waiting.call.take() {
                if let Some(files) = waiting.files.remove(&named) {
                    renamed |= self.rekey(files, &real);
                }
            }
        }
        resolving.retain(|waiting| !waiting.files.is_empty() && !self.late(&waiting.call));
        self.resolving = resolving;
        // A file may now be one of those that are open, or be gone.
        if renamed {
            self.recount();
        }
    }

    /// Takes in the folders resolved of the open files.
    fn take_open(&mut self) {
        let Some(open) = &mut self.open else {
            return;
        };
        let Some(call) = &open.call else {
            return;
        };
        let mut found = false;
        for (named, real) in call.take() {
            for path in open.waits.remove(&named).unwrap_or_default() {
                found |= open.keys.insert(key(&real, &path));
            }
        }
        let answered = open.asked.iter().all(|f| !open.waits.contains_key(f));
        if answered || call.late(self.patience, self.resolve_limit) {
            open.call = None;
        }
        if found {
            self.recount();
        }
    }

    /// Lists, once they are found, the files of `folder` whose kind is already in the list; of
    /// every kind when it holds none of those, or the list is empty. Subfolders are not entered.
    pub fn add_folder(&mut self, folder: &Path) {
        if self.running() || is_address(folder) {
            return;
        }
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
        // None found may be a computer that was too busy to answer.
        if self.encoders == Some(EncoderCaps::default()) {
            self.asked_encoders = false;
            self.ask_encoders();
        }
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
        self.resolving.clear();
        self.state = State::Choosing;
        self.asks = false;
        self.seeded = false;
        self.warnings.clear();
        self.copied = 0;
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

    /// Which files the player has open (every part of a split recording), with the `ffmpeg`
    /// stream of the sound track being heard, as [`crate::Player::heard_audio`] tells them;
    /// `None` when nothing is open. Of those files, converted for their sound, that track is taken
    /// rather than the default one. It stands until the next call: make one right before
    /// [`Session::start`], as the person may have changed the track since the file was added.
    ///
    /// A listed file is one of them by the name it was listed with, or by its folder: only a
    /// listed file with the name of an open one can be that by another name of its folder, and
    /// only then is the folder of the open one resolved, as those of the files added are, away
    /// from this thread. One given up is asked again by [`Session::start`].
    pub fn set_open_file(&mut self, open: Option<(Vec<PathBuf>, Option<i64>)>) {
        let open = open.and_then(|(mut paths, stream)| {
            paths.retain(|path| !is_address(path));
            Some((paths, stream?))
        });
        let Some((paths, stream)) = open else {
            if self.open.take().is_some() {
                self.recount();
            }
            return;
        };
        match &mut self.open {
            Some(open) if open.paths == paths => {
                if std::mem::replace(&mut open.stream, stream) == stream {
                    return;
                }
            }
            _ => {
                self.open = Some(opened(paths, stream));
                self.ask_open();
            }
        }
        self.recount();
    }

    /// Has the folders of the open files resolved that a listed file may be in, unless they are
    /// being asked about and may still answer in time.
    fn ask_open(&mut self) {
        let Some(open) = &self.open else {
            return;
        };
        let wanted = open.wanted(&self.files);
        let under_way = open.call.as_ref().is_some_and(|call| !self.late(call));
        if wanted.is_empty() || under_way && wanted.is_subset(&open.asked) {
            return;
        }
        let call = self.ask_resolved(wanted.iter().cloned().collect());
        if let Some(open) = &mut self.open {
            open.asked = wanted;
            open.call = call;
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
        // Again, for a folder given up since it was asked.
        self.ask_open();
        let chosen = self.saved.folder.is_some();
        let folders: HashSet<PathBuf> = match &self.saved.folder {
            Some(chosen) => HashSet::from([chosen.clone()]),
            None => self
                .files
                .iter()
                .map(|f| folder(&f.path).to_path_buf())
                .collect(),
        };
        if !chosen
            && folders
                .iter()
                .any(|dir| self.blocked.contains(dir) || (self.lent)(dir))
        {
            self.asks = true;
            return Start::NeedsFolder;
        }
        let writer = Arc::clone(&self.writer);
        let call = reading::ask(
            "convert destination",
            &self.shared,
            folders.iter().cloned().collect(),
            (self.check_limit, Duration::MAX),
            move |folder| writer.can_write(folder, chosen),
        );
        let Some(call) = call else {
            // The batch says it itself when it cannot write.
            self.begin();
            return Start::Started;
        };
        self.checking = Some(Check {
            waits: folders,
            call,
        });
        Start::Checking
    }

    /// Starts the batch once every folder of the check has said it can be written, or gives it up
    /// at the first that cannot, or when no other says in time.
    fn take_checked(&mut self) -> Option<Notice> {
        let check = self.checking.as_mut()?;
        let mut refused = false;
        for (folder, writable) in check.call.take() {
            refused |= check.waits.remove(&folder) && !writable;
        }
        let answered = check.waits.is_empty();
        if refused || (!answered && check.call.late(self.check_limit, Duration::MAX)) {
            self.checking = None;
            self.asks = true;
            return Some(Notice::CannotWrite);
        }
        // A listed file may be the open one by another name of its folder.
        let told = self.open.as_ref().is_none_or(|open| {
            open.call.as_ref().is_none_or(|call| self.late(call))
                || open.wanted(&self.files).is_empty()
        });
        // A folder still being listed may bring files whose folders were not asked about.
        if answered && told && self.scanning == 0 {
            self.checking = None;
            self.begin();
        }
        None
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
        let heard = self.open.as_ref().map(|open| {
            let places = self.files.iter().enumerate();
            let at = places.filter(|(_, file)| open.holds(file));
            (at.map(|(at, _)| at).collect(), open.stream)
        });
        let read = self.files.iter().enumerate();
        let read = read.filter_map(|(at, file)| match &file.read {
            Some(Some(Facts::Picture(facts))) => Some((at, Arc::clone(facts))),
            _ => None,
        });
        let read = read.collect();
        self.state = State::Running(Batch::start_with(
            writer,
            (self.limits)(),
            files,
            Chosen {
                choices,
                heard,
                playing: self.playing,
                read,
            },
            self.destination(),
            Arc::clone(&self.shared.tools),
            Arc::clone(&self.shared.events),
        ));
    }

    /// Whether a video plays in the application or is cast by it: the batch then leaves it room on
    /// the graphics card, from the next file it starts. Cheap when it has not changed.
    pub fn set_playing(&mut self, playing: bool) {
        if self.playing == playing {
            return;
        }
        self.playing = playing;
        if let State::Running(batch) = &self.state {
            batch.set_playing(playing);
        }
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
        let (arrived, scans) = {
            let mut inbox = lock(&self.shared.inbox);
            let arrived = self.capabilities.is_none() && inbox.capabilities.is_some();
            if arrived {
                self.capabilities.clone_from(&inbox.capabilities);
            }
            (arrived, std::mem::take(&mut inbox.scans))
        };
        let answer = lock(&self.shared.inbox).encoders.take();
        let answered = answer.is_some();
        if answered {
            self.encoders = answer;
        }
        // A header may have been taken in before it was known what the formats lose.
        if arrived || answered {
            self.recount();
        }
        for scan in scans {
            if scan.list != self.list {
                continue;
            }
            self.scanning -= 1;
            // By path too, as for `add`: a key may be of another name of the folder.
            let named = self.listed_paths();
            if scan
                .files
                .iter()
                .all(|(path, _, key)| named.contains(path) || self.keys.contains(key))
            {
                continue;
            }
            if matches!(self.state, State::Done { .. }) {
                self.empty();
            }
            let named = self.listed_paths();
            for (path, kind, key) in scan.files {
                if !named.contains(&path) {
                    self.list_file(path, kind, key);
                }
            }
            self.seeded = false;
            self.checking = None;
            self.ask_open();
            look(&self.shared);
        }
        self.take_resolved();
        self.take_open();
        let mut notices: Vec<Notice> = self.take_checked().into_iter().collect();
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
                    waiting: kind == Kind::Video && self.awaits_encoders(),
                    copied: match kind {
                        Kind::Video if self.all_read(kind) => self.copied,
                        _ => 0,
                    },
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
            || self.awaits_encoders()
            || self
                .resolving
                .iter()
                .any(|waiting| !self.late(&waiting.call))
    }

    fn finish(&mut self, mut summary: Summary) {
        self.seen = false;
        // With no card that could have done it there is nothing to tell.
        if !self.encoders.is_some_and(|encoders| encoders.has_card()) {
            summary.without_card = 0;
        }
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
            // One that took some files and is still there can take the others.
            Some(_) if whole && (summary.made.is_empty() || summary.folder_gone) => {
                // A folder that is gone may fail its files in other words.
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
    /// to be listed already. Whether any changed.
    fn rekey(&mut self, files: Vec<(u64, PathBuf)>, real: &Path) -> bool {
        let mut changed = false;
        for (id, path) in files {
            let Ok(at) = self.files.binary_search_by_key(&id, |file| file.id) else {
                continue;
            };
            let key = key(real, &path);
            if self.files[at].key == key {
                continue;
            }
            changed = true;
            self.keys.remove(&self.files[at].key);
            if self.keys.insert(key.clone()) {
                self.files[at].key = key;
            } else {
                self.files.remove(at);
            }
        }
        changed
    }

    /// Whether Convert no longer waits for these folders to be resolved.
    fn late(&self, call: &Call<PathBuf>) -> bool {
        call.late(self.patience, self.resolve_limit)
    }

    fn listed_paths(&self) -> HashSet<PathBuf> {
        self.files.iter().map(|file| file.path.clone()).collect()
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
        // Not for the others, which may be thousands.
        if kind == Kind::Video {
            self.ask_encoders();
        }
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
        let chosen = self.chosen();
        for (id, facts) in read {
            // A file that is no longer listed has none. One that was being read when the looking
            // stopped and started again is read twice, and counted once.
            if let Ok(at) = self.files.binary_search_by_key(&id, |file| file.id)
                && self.files[at].read.is_none()
            {
                self.files[at].read = Some(facts);
                count(
                    (&mut self.warnings, &mut self.copied),
                    &self.files[at],
                    &chosen,
                    self.open.as_ref(),
                );
            }
        }
    }

    /// Counts the losses again, after a change of choice or of the list. No file is read.
    fn recount(&mut self) {
        self.take_read();
        self.warnings.clear();
        self.copied = 0;
        let chosen = self.chosen();
        for file in &self.files {
            count(
                (&mut self.warnings, &mut self.copied),
                file,
                &chosen,
                self.open.as_ref(),
            );
        }
    }

    /// What the plans of the panel are made with.
    fn chosen(&self) -> Planning {
        Planning {
            choices: self.choices(),
            capabilities: self.capabilities.clone(),
            encoders: self.encoders,
            tools: Arc::clone(&self.shared.tools),
        }
    }

    /// Whether every listed file of `kind` has been read, or could not be.
    fn all_read(&self, kind: Kind) -> bool {
        self.files
            .iter()
            .all(|file| file.kind != kind || file.read.is_some())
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
        if kind == Kind::Video && self.encoders.is_none() {
            return Vec::new();
        }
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

/// What the panel plans a file with, to say what becomes of it.
struct Planning {
    choices: Choices,
    capabilities: Option<Capabilities>,
    encoders: Option<EncoderCaps>,
    tools: Arc<Tools>,
}

/// Adds to `warnings` what the chosen format and quality lose of `file`, once it has been read,
/// and to `copied` a video that needs no encoding and loses nothing.
fn count(
    (warnings, copied): (&mut Vec<Warning>, &mut usize),
    file: &Entry,
    planning: &Planning,
    open: Option<&Open>,
) {
    let (Some(Some(facts)), Some(capabilities)) = (&file.read, &planning.capabilities) else {
        return;
    };
    let (choice, encoders) = match file.kind {
        Kind::Audio => (planning.choices.audio, EncoderCaps::default()),
        Kind::Picture => (planning.choices.picture, EncoderCaps::default()),
        Kind::Video => match planning.encoders {
            Some(encoders) => (planning.choices.video, encoders),
            None => return,
        },
    };
    let heard = open.filter(|open| open.holds(file)).map(|open| open.stream);
    let ffmpeg = planning.tools.ffmpeg.as_deref();
    let work = match plan_file(facts, choice, capabilities, &encoders, heard, ffmpeg) {
        Plan::Work(work) => work,
        // The photo stays as it is, but its clip was left out of the list.
        Plan::Skip(_) if is_live(facts) => return Warning::count(warnings, Loss::Clip),
        _ => return,
    };
    let whole = work.lost.is_empty();
    for loss in work.lost {
        Warning::count(warnings, loss);
    }
    *copied += usize::from(whole && matches!(&work.task, Task::Video(plan) if plan.copies_all()));
}

/// A photo with the clip of a Live Photo beside it.
fn is_live(facts: &Facts) -> bool {
    matches!(facts, Facts::Picture(facts) if facts.lost.contains(&Dropped::LivePhoto))
}

impl Drop for Session {
    fn drop(&mut self) {
        // The application is not woken for a session that is gone.
        self.shared.events.set_waker(|| {});
        self.gone.store(true, Ordering::SeqCst);
        self.stop_looking();
        // A batch that is running is dropped with the state: cancelled, and waited for briefly.
    }
}

/// The writer of the session, which has already been asked what it can write. How much memory is free is
/// asked for each batch.
struct Known {
    writer: Arc<dyn Writer>,
    capabilities: Capabilities,
}

impl Writer for Known {
    fn capabilities(&self) -> Result<Capabilities, Failure> {
        Ok(self.capabilities.with_room_now())
    }

    fn write(
        &self,
        task: &Task,
        source: &Path,
        output: &Path,
        cancel: &AtomicBool,
        on_time: &(dyn Fn(f64) + Sync),
    ) -> Result<Vec<Loss>, Unmade> {
        self.writer.write(task, source, output, cancel, on_time)
    }

    fn encoders(&self, cancel: &AtomicBool) -> Result<EncoderCaps, Failure> {
        self.writer.encoders(cancel)
    }

    fn encodes(&self, case: ProbeCase, cancel: &AtomicBool) -> Result<bool, Failure> {
        self.writer.encodes(case, cancel)
    }

    fn close(&self) {
        self.writer.close();
    }

    fn decoded(&self, source: &Path, stream: i64, cancel: &AtomicBool) -> Option<f64> {
        self.writer.decoded(source, stream, cancel)
    }

    fn free_space(&self, dir: &Path) -> Option<u64> {
        self.writer.free_space(dir)
    }
}

/// Whether files of this kind can be converted.
pub(super) fn converted(kind: MediaKind) -> bool {
    bar_kind(kind).is_some()
}

pub(super) fn bar_kind(kind: MediaKind) -> Option<Kind> {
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

/// `folder` made whole by its name alone: no disk is asked.
fn as_named(folder: &Path) -> PathBuf {
    std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf())
}

/// What two paths of one file have in common: the canonical folder and the name. The file itself
/// is not asked about, which would be too slow for a long list.
fn key(folder: &Path, path: &Path) -> OsString {
    let mut path = folder.join(path.file_name().unwrap_or_default());
    // One spelling, whether the folder was resolved or not.
    if let Some(plain) = path.to_str().and_then(without_verbatim_prefix) {
        path = plain.into();
    }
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
