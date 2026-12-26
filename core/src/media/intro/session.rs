//! The session around "mark the intro", shared by every app: the start the user marked, the mark of
//! the open folder, what searches found for each file, the worker that marks and then searches the
//! folder, the lookup for the file that opens, cancelling and forgetting.
//!
//! An app asks (`set_start`, `mark_range`, `lookup`, `clear`, `stop_all`...) and is told through one
//! report callback; it only shows texts and wakes its window. The rules the three apps used to
//! repeat live here:
//! - every worker belongs to a run; a run that was cancelled or replaced records and reports nothing;
//! - the slot of a run is free before its end is reported, so the app can start the next one in the
//!   callback;
//! - no lock is held while the callback runs;
//! - a panic in a worker ends its run with a failure instead of leaving the slot taken;
//! - the identity (path, size, time) of a file is read by the worker that searched it, never by the
//!   window thread, and forgotten when the file opens again, so a file replaced in place misses.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::{
    EpisodeIdentity, Found, IntroError, IntroMark, MAX_MARK_SECONDS, MIN_MARK_SECONDS, MarkInfo,
};
use crate::common::util::lock;

/// What the session needs from the disk and from ffmpeg. The apps use [`DiskScanner`]; tests use a
/// fake one.
pub trait IntroScanner: Send + Sync + 'static {
    /// Marking and searching are possible (ffmpeg is there).
    fn ready(&self) -> bool;
    /// Called first on every thread the session starts (an app lowers its priority here).
    fn thread_start(&self) {}
    /// The mark kept for `folder`.
    fn load_mark(&self, folder: &Path) -> Option<IntroMark>;
    /// No mark is kept for `folder`: it was never made or was forgotten. A mark that cannot be read
    /// is not absent.
    fn mark_absent(&self, folder: &Path) -> bool;
    /// Reads the identity of `path`, marks `start..end` of it and keeps the mark.
    fn make_mark(
        &self,
        path: &Path,
        range: (f64, f64),
        info: &MarkInfo,
        stop: &Arc<AtomicBool>,
    ) -> Result<(IntroMark, EpisodeIdentity, Found), IntroError>;
    /// Searches `media` for `mark` (or answers from what was kept) and tells the identity it read.
    fn search(
        &self,
        media: &Path,
        mark: &IntroMark,
        stop: &Arc<AtomicBool>,
    ) -> Result<(EpisodeIdentity, Option<Found>), IntroError>;
    /// The identity `path` has now.
    fn identity(&self, path: &Path) -> Result<EpisodeIdentity, IntroError>;
    /// The files to search after `path` was marked, in the order to search them.
    fn others(&self, path: &Path) -> Vec<PathBuf>;
    /// Forgets the mark kept for `folder`.
    fn clear_mark(&self, folder: &Path) -> Result<(), IntroError>;
    /// Removes the answers kept for a forgotten mark (slow: runs on a thread of its own).
    fn prune(&self, folder: &Path);
}

/// The scanner of the apps: marks and answers kept in `dir`, audio read by `ffmpeg`.
pub struct DiskScanner {
    dir: PathBuf,
    finder: Box<dyn Fn() -> Option<PathBuf> + Send + Sync>,
    thread_hook: Option<fn()>,
}

impl DiskScanner {
    /// `finder` is asked for ffmpeg every time it is needed, so one installed while the app runs is found.
    pub fn new(dir: PathBuf, finder: impl Fn() -> Option<PathBuf> + Send + Sync + 'static) -> Self {
        Self {
            dir,
            finder: Box::new(finder),
            thread_hook: None,
        }
    }

    /// Runs `hook` first on every thread the session starts.
    pub fn with_thread_hook(mut self, hook: fn()) -> Self {
        self.thread_hook = Some(hook);
        self
    }

    fn ffmpeg(&self) -> Result<PathBuf, IntroError> {
        (self.finder)()
            .filter(|p| p.is_file())
            .ok_or_else(|| IntroError::Audio("ffmpeg is missing".into()))
    }
}

impl IntroScanner for DiskScanner {
    fn ready(&self) -> bool {
        self.ffmpeg().is_ok()
    }

    fn thread_start(&self) {
        if let Some(hook) = self.thread_hook {
            hook();
        }
    }

    fn load_mark(&self, folder: &Path) -> Option<IntroMark> {
        super::load_mark(&self.dir, folder)
    }

    fn mark_absent(&self, folder: &Path) -> bool {
        matches!(
            std::fs::metadata(super::mark_path(&self.dir, folder)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound
        )
    }

    fn make_mark(
        &self,
        path: &Path,
        (start, end): (f64, f64),
        info: &MarkInfo,
        stop: &Arc<AtomicBool>,
    ) -> Result<(IntroMark, EpisodeIdentity, Found), IntroError> {
        let episode = EpisodeIdentity::read(path)?;
        let mark = super::mark_file(&self.ffmpeg()?, path, start, end, info, stop)?;
        let found = Found {
            start,
            end,
            votes: 0,
            partial: false,
        };
        super::save_mark(&self.dir, path, &episode, &mark, found, stop)?;
        Ok((mark, episode, found))
    }

    fn search(
        &self,
        media: &Path,
        mark: &IntroMark,
        stop: &Arc<AtomicBool>,
    ) -> Result<(EpisodeIdentity, Option<Found>), IntroError> {
        super::search_cached(&self.dir, &self.ffmpeg()?, media, mark, stop)
    }

    fn identity(&self, path: &Path) -> Result<EpisodeIdentity, IntroError> {
        EpisodeIdentity::read(path)
    }

    fn others(&self, path: &Path) -> Vec<PathBuf> {
        let items = crate::library::playlist::FolderPlaylist::for_file(path);
        super::search_order(items.items(), path)
    }

    fn clear_mark(&self, folder: &Path) -> Result<(), IntroError> {
        super::clear_mark(&self.dir, folder)
    }

    fn prune(&self, folder: &Path) {
        super::prune_cached_results(&self.dir, folder);
    }
}

/// What the session tells the app. Every report of a worker carries the run it belongs to.
#[derive(Debug, Clone, PartialEq)]
pub enum IntroReport {
    /// The mark is made and kept; the other episodes are searched next.
    Marked {
        run: u64,
        path: PathBuf,
        found: Found,
        hashes: usize,
    },
    /// The mark could not be made (or the run broke down). The marking slot is free.
    MarkFailed { run: u64, error: IntroError },
    /// One file was searched (or answered from what was kept) and the answer is recorded.
    Searched {
        run: u64,
        path: PathBuf,
        episode: EpisodeIdentity,
        found: Option<Found>,
    },
    /// All the other episodes were searched. The marking slot is free.
    ScanDone {
        run: u64,
        found: usize,
        total: usize,
    },
    /// The folder has no mark, or the search of the file failed. The lookup slot is free.
    NoMark { run: u64, path: PathBuf },
}

impl IntroReport {
    /// The run the report belongs to.
    pub fn run(&self) -> u64 {
        match self {
            Self::Marked { run, .. }
            | Self::MarkFailed { run, .. }
            | Self::Searched { run, .. }
            | Self::ScanDone { run, .. }
            | Self::NoMark { run, .. } => *run,
        }
    }
}

/// The callback the reports go to. It runs on a worker thread, with no lock held: it may call back
/// into the session.
pub type IntroReporter = Arc<dyn Fn(IntroReport) + Send + Sync>;

/// Why a mark was not started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkRefusal {
    /// No start was marked in this file.
    NoStart,
    /// The stretch is shorter or longer than allowed.
    BadRange,
    /// Marking is not possible (no ffmpeg).
    Unavailable,
    /// The worker thread could not start.
    CannotStart,
}

/// What `lookup` did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LookupStart {
    /// The answer is already known for this file as it was last searched.
    Known(Option<Found>),
    /// The folder scan is running and will report this file itself.
    Deferred,
    /// A worker is looking; its run number.
    Started(u64),
    /// No ffmpeg, or the thread could not start.
    Unavailable,
}

/// What `clear` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearOutcome {
    /// The mark and the state are gone.
    Cleared,
    /// The mark could not be removed and stays. `mark_changed`: the mark the session knows is now
    /// another one than before, so the app should rebuild what it offers.
    Failed { mark_changed: bool },
}

#[derive(Clone)]
struct Run {
    id: u64,
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
struct State {
    /// The start the user marked and the file it is in, waiting for the end.
    pending: Option<(PathBuf, f64)>,
    /// The folder `mark` and `results` belong to.
    folder: Option<PathBuf>,
    mark: Option<Arc<IntroMark>>,
    /// What searches found so far, by episode identity and mark id.
    results: HashMap<(EpisodeIdentity, String), Option<Found>>,
    /// The identity a worker read for each file it searched.
    identities: HashMap<PathBuf, EpisodeIdentity>,
    /// Marking and then searching the folder.
    scan: Option<Run>,
    /// Looking for the intro in the open file.
    lookup: Option<Run>,
    /// The run of the last scan / lookup that was started and not cancelled since, also after it
    /// ended: tells a report that waited in the app's queue from one of a cancelled run.
    scan_live: u64,
    lookup_live: u64,
}

/// Run numbers are unique in the process, so a report that outlives its session is never live in
/// another one.
static NEXT_RUN: AtomicU64 = AtomicU64::new(1);

impl State {
    fn new_run(&mut self) -> Run {
        Run {
            id: NEXT_RUN.fetch_add(1, Ordering::SeqCst),
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    fn stop_lookup(&mut self) {
        self.lookup_live = 0;
        if let Some(run) = self.lookup.take() {
            run.stop.store(true, Ordering::SeqCst);
        }
    }

    fn stop_all(&mut self) {
        self.stop_lookup();
        self.scan_live = 0;
        if let Some(run) = self.scan.take() {
            run.stop.store(true, Ordering::SeqCst);
        }
    }

    /// Starts over for `folder`, keeping only the run counter.
    fn reset(&mut self, folder: Option<PathBuf>) {
        self.stop_all();
        *self = State {
            folder,
            ..State::default()
        };
    }

    fn set_folder(&mut self, folder: Option<PathBuf>) {
        if self.folder != folder {
            self.reset(folder);
        }
    }

    fn scan_is(&self, run: u64) -> bool {
        self.scan.as_ref().is_some_and(|r| r.id == run)
    }

    fn lookup_is(&self, run: u64) -> bool {
        self.lookup.as_ref().is_some_and(|r| r.id == run)
    }

    fn known_result(&self, path: &Path) -> Option<Option<Found>> {
        let mark = self.mark.as_ref()?;
        let episode = self.identities.get(path)?.clone();
        self.results.get(&(episode, mark.id.clone())).copied()
    }

    /// Keeps what a search found, if it is for the mark the session has now (a mark changed
    /// meanwhile, here or in another window, makes it an answer for nobody). False: not kept.
    fn record(
        &mut self,
        path: &Path,
        episode: &EpisodeIdentity,
        mark_id: &str,
        found: Option<Found>,
    ) -> bool {
        if self.mark.as_ref().is_none_or(|m| m.id != mark_id) {
            return false;
        }
        self.results
            .insert((episode.clone(), mark_id.to_owned()), found);
        self.identities.insert(path.to_path_buf(), episode.clone());
        true
    }
}

struct Shared {
    scanner: Arc<dyn IntroScanner>,
    report: IntroReporter,
    state: Mutex<State>,
}

impl Shared {
    fn spawn(
        self: &Arc<Self>,
        name: &str,
        work: impl FnOnce(&Arc<Shared>) + Send + 'static,
    ) -> std::io::Result<()> {
        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                me.scanner.thread_start();
                work(&me);
            })
            .map(drop)
    }

    /// Tells the app; never called with the state locked.
    fn tell(&self, report: IntroReport) {
        (self.report)(report);
    }

    fn scan_worker(self: &Arc<Self>, run: Run, path: PathBuf, range: (f64, f64), info: MarkInfo) {
        let outcome = catch_unwind(AssertUnwindSafe(|| self.scan(&run, &path, range, &info)));
        if outcome.is_err() {
            log::warn!("intro: the marking run panicked");
            self.end_scan(
                run.id,
                IntroReport::MarkFailed {
                    run: run.id,
                    error: IntroError::Audio("the intro run broke down".into()),
                },
            );
        }
    }

    /// Frees the scan slot of `run` and tells the end, unless the run was cancelled or replaced.
    fn end_scan(&self, run: u64, report: IntroReport) {
        {
            let mut st = lock(&self.state);
            if !st.scan_is(run) {
                return;
            }
            st.scan = None;
        }
        self.tell(report);
    }

    fn scan(&self, run: &Run, path: &Path, range: (f64, f64), info: &MarkInfo) {
        let (mark, episode, found) = match self.scanner.make_mark(path, range, info, &run.stop) {
            Ok(made) => made,
            Err(IntroError::Cancelled) => return,
            Err(error) => {
                log::warn!("intro: marking failed: {error}");
                self.end_scan(run.id, IntroReport::MarkFailed { run: run.id, error });
                return;
            }
        };
        let mark = Arc::new(mark);
        {
            let mut st = lock(&self.state);
            if !st.scan_is(run.id) {
                return;
            }
            st.results.clear();
            st.mark = Some(Arc::clone(&mark));
            st.record(path, &episode, &mark.id, Some(found));
        }
        self.tell(IntroReport::Marked {
            run: run.id,
            path: path.to_path_buf(),
            found,
            hashes: mark.hash_count(),
        });
        let others = self.scanner.others(path);
        let (mut found_count, total) = (0, others.len());
        for other in others {
            if run.stop.load(Ordering::SeqCst) {
                return;
            }
            match self.search_now(&other, &mark, &run.stop) {
                Ok((episode, found)) => {
                    found_count += usize::from(found.is_some());
                    let kept = {
                        let mut st = lock(&self.state);
                        if !st.scan_is(run.id) {
                            return;
                        }
                        st.record(&other, &episode, &mark.id, found)
                    };
                    if !kept {
                        // The mark changed under the run: it cannot go on, and its slot is freed.
                        self.end_scan(
                            run.id,
                            IntroReport::MarkFailed {
                                run: run.id,
                                error: IntroError::Store("the intro mark changed".into()),
                            },
                        );
                        return;
                    }
                    self.tell(IntroReport::Searched {
                        run: run.id,
                        path: other,
                        episode,
                        found,
                    });
                }
                Err(IntroError::Cancelled) => return,
                Err(e) => log::warn!("intro: search of {} failed: {e}", other.display()),
            }
        }
        self.end_scan(
            run.id,
            IntroReport::ScanDone {
                run: run.id,
                found: found_count,
                total,
            },
        );
    }

    /// Searches `media` and checks that the file is still the one that was searched: a file replaced
    /// meanwhile gets no answer from the old content.
    fn search_now(
        &self,
        media: &Path,
        mark: &IntroMark,
        stop: &Arc<AtomicBool>,
    ) -> Result<(EpisodeIdentity, Option<Found>), IntroError> {
        let (episode, found) = self.scanner.search(media, mark, stop)?;
        if self.scanner.identity(media).as_ref() == Ok(&episode) {
            Ok((episode, found))
        } else {
            Err(IntroError::EpisodeChanged)
        }
    }

    fn lookup_worker(self: &Arc<Self>, run: Run, path: PathBuf) {
        let outcome = catch_unwind(AssertUnwindSafe(|| self.lookup(&run, &path)));
        let no_mark = |path| IntroReport::NoMark { run: run.id, path };
        let (mark_id, report) = match outcome {
            Ok(Some(done)) => done,
            Ok(None) => return,
            Err(_) => {
                log::warn!("intro: the lookup panicked");
                (None, no_mark(path))
            }
        };
        {
            let mut st = lock(&self.state);
            if !st.lookup_is(run.id) {
                return;
            }
            st.lookup = None;
            if let (
                Some(mark_id),
                IntroReport::Searched {
                    path,
                    episode,
                    found,
                    ..
                },
            ) = (&mark_id, &report)
                && !st.record(path, episode, mark_id, *found)
            {
                // The mark changed while this searched: the answer is for nobody.
                return;
            }
        }
        self.tell(report);
    }

    /// The mark id searched with and the report for the file; `None` when the search was
    /// cancelled. The mark is the one kept for the folder: a mark forgotten or replaced elsewhere
    /// (another window) is seen here. A failed search leaves the session's mark as it is.
    fn lookup(&self, run: &Run, path: &Path) -> Option<(Option<String>, IntroReport)> {
        let no_mark = || {
            Some((
                None,
                IntroReport::NoMark {
                    run: run.id,
                    path: path.to_path_buf(),
                },
            ))
        };
        let folder = path.parent();
        let kept = folder.and_then(|f| self.scanner.load_mark(f)).map(Arc::new);
        // Only a mark that is really absent drops the one in memory; a read error keeps it.
        let absent = kept.is_none() && folder.is_none_or(|f| self.scanner.mark_absent(f));
        {
            let mut st = lock(&self.state);
            if !st.lookup_is(run.id) {
                return None;
            }
            match &kept {
                Some(kept) if st.mark.as_ref().is_none_or(|m| m.id != kept.id) => {
                    st.mark = Some(Arc::clone(kept));
                    st.results.clear();
                }
                None if absent && st.mark.is_some() => {
                    st.mark = None;
                    st.results.clear();
                }
                _ => {}
            }
        }
        let Some(mark) = kept.or_else(|| lock(&self.state).mark.clone()) else {
            return no_mark();
        };
        match self.search_now(path, &mark, &run.stop) {
            Ok((episode, found)) => Some((
                Some(mark.id.clone()),
                IntroReport::Searched {
                    run: run.id,
                    path: path.to_path_buf(),
                    episode,
                    found,
                },
            )),
            Err(IntroError::Cancelled) => None,
            Err(e) => {
                log::warn!("intro: search of {} failed: {e}", path.display());
                no_mark()
            }
        }
    }
}

/// The intro of the series in the open folder, for one window.
#[derive(Clone)]
pub struct IntroSession {
    shared: Arc<Shared>,
}

impl IntroSession {
    pub fn new(scanner: Arc<dyn IntroScanner>, report: IntroReporter) -> Self {
        Self {
            shared: Arc::new(Shared {
                scanner,
                report,
                state: Mutex::new(State::default()),
            }),
        }
    }

    /// The folder of the open file. Another folder drops everything learnt and stops every run.
    pub fn set_folder(&self, folder: Option<PathBuf>) {
        lock(&self.shared.state).set_folder(folder);
    }

    /// Nothing is open any more: every run stops and everything learnt is dropped.
    pub fn close(&self) {
        lock(&self.shared.state).reset(None);
    }

    /// Stops every run; what was learnt stays.
    pub fn stop_all(&self) {
        lock(&self.shared.state).stop_all();
    }

    /// Stops the lookup for the open file, not the folder scan.
    pub fn stop_lookup(&self) {
        lock(&self.shared.state).stop_lookup();
    }

    /// A file opened again may have been replaced: its identity is read anew by the next search.
    pub fn forget_identity(&self, path: &Path) {
        lock(&self.shared.state).identities.remove(path);
    }

    /// `run` was started and not cancelled or replaced since (it may have ended). An app drops a report
    /// that waited in its queue while this turned false.
    pub fn is_live(&self, run: u64) -> bool {
        let st = lock(&self.shared.state);
        run != 0 && (st.scan_live == run || st.lookup_live == run)
    }

    /// The marking run (which then searches the folder) is going.
    pub fn is_scanning(&self) -> bool {
        lock(&self.shared.state).scan.is_some()
    }

    /// The session has a mark, or one is being made.
    pub fn has_mark(&self) -> bool {
        let st = lock(&self.shared.state);
        st.mark.is_some() || st.scan.is_some()
    }

    /// The mark of the folder, as far as the session knows it.
    pub fn mark(&self) -> Option<Arc<IntroMark>> {
        lock(&self.shared.state).mark.clone()
    }

    /// What was found for `path` as it was last searched: `None` when unknown, and also when the file
    /// opened again since (its identity is not read here, on the window thread).
    pub fn known_result(&self, path: &Path) -> Option<Option<Found>> {
        lock(&self.shared.state).known_result(path)
    }

    /// The user marked where the intro starts in `path`.
    pub fn set_start(&self, path: &Path, start: f64) {
        lock(&self.shared.state).pending = Some((path.to_path_buf(), start));
    }

    /// The start marked in `path`, waiting for the end.
    pub fn pending_start(&self, path: &Path) -> Option<f64> {
        let st = lock(&self.shared.state);
        st.pending
            .as_ref()
            .filter(|(p, _)| p == path)
            .map(|(_, start)| *start)
    }

    /// The user marked the end at `end` in `path`: marks the stretch from the start marked before.
    pub fn finish_mark(&self, path: &Path, end: f64, info: MarkInfo) -> Result<u64, MarkRefusal> {
        let start = self.pending_start(path).ok_or(MarkRefusal::NoStart)?;
        if !(MIN_MARK_SECONDS..=MAX_MARK_SECONDS).contains(&(end - start)) {
            return Err(MarkRefusal::BadRange);
        }
        self.mark_range(path, start, end, info)
    }

    /// Marks `start..end` of `path`, then searches the other files of the folder. Replaces a run that
    /// is going and forgets what was learnt for the earlier mark. Returns the run number.
    pub fn mark_range(
        &self,
        path: &Path,
        start: f64,
        end: f64,
        info: MarkInfo,
    ) -> Result<u64, MarkRefusal> {
        if !self.shared.scanner.ready() {
            return Err(MarkRefusal::Unavailable);
        }
        let run = {
            let mut st = lock(&self.shared.state);
            st.set_folder(path.parent().map(Path::to_path_buf));
            st.stop_all();
            let run = st.new_run();
            st.scan = Some(run.clone());
            st.scan_live = run.id;
            st.pending = None;
            st.mark = None;
            st.results.clear();
            run
        };
        let id = run.id;
        let path = path.to_path_buf();
        let spawned = self.shared.spawn("lanterna-intro-scan", move |me| {
            me.scan_worker(run, path, (start, end), info);
        });
        if let Err(e) = spawned {
            log::warn!("intro: cannot start marking: {e}");
            let mut st = lock(&self.shared.state);
            if st.scan_is(id) {
                st.scan = None;
            }
            return Err(MarkRefusal::CannotStart);
        }
        Ok(id)
    }

    /// Looks for the intro of the open file `path` in the mark of its folder. With `from_memory`, an
    /// answer already known is returned at once; a folder scan that is going owns the searches.
    pub fn lookup(&self, path: &Path, from_memory: bool) -> LookupStart {
        let ready = self.shared.scanner.ready();
        let run = {
            let mut st = lock(&self.shared.state);
            st.set_folder(path.parent().map(Path::to_path_buf));
            if from_memory && let Some(found) = st.known_result(path) {
                return LookupStart::Known(found);
            }
            if st.scan.is_some() {
                return LookupStart::Deferred;
            }
            if !ready {
                return LookupStart::Unavailable;
            }
            st.stop_lookup();
            let run = st.new_run();
            st.lookup = Some(run.clone());
            st.lookup_live = run.id;
            run
        };
        let id = run.id;
        let file = path.to_path_buf();
        let spawned = self.shared.spawn("lanterna-intro-lookup", move |me| {
            me.lookup_worker(run, file);
        });
        if let Err(e) = spawned {
            log::warn!("intro: cannot start the search: {e}");
            let mut st = lock(&self.shared.state);
            if st.lookup_is(id) {
                st.lookup = None;
            }
            return LookupStart::Unavailable;
        }
        LookupStart::Started(id)
    }

    /// Forgets the mark of the series in `folder`, the answers kept for it and everything the session
    /// learnt, and stops every run.
    pub fn clear(&self, folder: &Path) -> ClearOutcome {
        lock(&self.shared.state).stop_all();
        if let Err(e) = self.shared.scanner.clear_mark(folder) {
            log::warn!("intro: cannot forget the mark of {}: {e}", folder.display());
            let saved = self.shared.scanner.load_mark(folder);
            let mut st = lock(&self.shared.state);
            let mark_changed = match saved {
                Some(saved) if st.mark.as_ref().is_none_or(|m| m.id != saved.id) => {
                    st.mark = Some(Arc::new(saved));
                    st.results.clear();
                    true
                }
                _ => false,
            };
            return ClearOutcome::Failed { mark_changed };
        }
        lock(&self.shared.state).reset(Some(folder.to_path_buf()));
        log::info!("intro: mark of {} cleared", folder.display());
        let folder = folder.to_path_buf();
        if let Err(e) = self
            .shared
            .spawn("lanterna-intro-prune", move |me| me.scanner.prune(&folder))
        {
            log::warn!("intro: cannot start cache cleanup: {e}");
        }
        ClearOutcome::Cleared
    }
}

#[cfg(test)]
mod tests;
