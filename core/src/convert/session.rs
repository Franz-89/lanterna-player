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
use super::output::name_key;
use super::plan::{Facts, Loss, Plan, Task, plan_file};
use super::read::is_address;
use super::{
    Capabilities, Choice, Choices, Destination, Failure, Format, Kind, Limits, Quality, Size,
};
use crate::common::util::{canonical_media_path, folder, lock, without_verbatim_prefix};
use crate::image::save::Dropped;
use crate::media::encoders::{EncoderCaps, ProbeCase};
use crate::media::formats::{MediaKind, SUBTITLE_EXTENSIONS, kind_of_path, lower_extension};
use crate::media::profile::{BarSet, MediaProfile};
use crate::video360::insta360;

mod listing;
mod planning;
mod reading;
mod run;
#[cfg(test)]
mod tests;

use listing::{Open, Resolving};
use run::Check;
#[cfg(test)]
use run::Known;

#[cfg(test)]
use reading::NO_THREADS;
use reading::{Call, Scan, Shared, look, spawn};
pub use reading::{folder_files, is_hidden};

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
    name_key(&path)
}
