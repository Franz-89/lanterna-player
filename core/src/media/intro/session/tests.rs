//! The session with a fake scanner: every transition, and the races between runs. The fake searches
//! only block where a test says so, and every wait is bounded.

use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Condvar, OnceLock};
use std::time::{Duration, Instant};

use super::*;

const WAIT: Duration = Duration::from_secs(10);

fn mark(id: &str) -> IntroMark {
    serde_json::from_value(serde_json::json!({
        "version": 2, "id": id, "seconds": 5.0, "episode_seconds": 60.0,
        "audio_index": 0, "hashes": vec![1; 100], "times": vec![0; 100]
    }))
    .unwrap()
}

fn found(start: f64) -> Found {
    Found {
        start,
        end: start + 20.0,
        votes: 50,
        partial: false,
    }
}

fn info() -> MarkInfo {
    MarkInfo {
        audio_index: 0,
        language: None,
        episode_seconds: 600.0,
    }
}

fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let until = Instant::now() + WAIT;
    while !ready() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A door a fake search waits at until the test opens it (or the run is stopped).
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
    entered: AtomicUsize,
}

impl Gate {
    fn pass(&self, stop: &AtomicBool) -> Result<(), IntroError> {
        self.entered.fetch_add(1, Ordering::SeqCst);
        let mut open = self.open.lock().unwrap();
        let until = Instant::now() + WAIT;
        while !*open {
            if stop.load(Ordering::SeqCst) {
                return Err(IntroError::Cancelled);
            }
            assert!(Instant::now() < until, "gate never opened");
            open = self
                .changed
                .wait_timeout(open, Duration::from_millis(5))
                .unwrap()
                .0;
        }
        Ok(())
    }

    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }

    fn wait_entered(&self, n: usize) {
        wait_until("a search to start", || {
            self.entered.load(Ordering::SeqCst) >= n
        });
    }
}

type SearchFn = dyn Fn(&Path, &Arc<AtomicBool>) -> Result<Option<Found>, IntroError> + Send + Sync;
type MakeFn = dyn Fn(&Arc<AtomicBool>) -> Result<(), IntroError> + Send + Sync;

struct Fake {
    ready: AtomicBool,
    saved: Mutex<Option<IntroMark>>,
    others: Mutex<Vec<PathBuf>>,
    sizes: Mutex<HashMap<PathBuf, u64>>,
    make: Mutex<Arc<MakeFn>>,
    search: Mutex<Arc<SearchFn>>,
    clear_fails: AtomicBool,
    unreadable: AtomicBool,
    cleared: AtomicUsize,
    pruned: Mutex<Vec<PathBuf>>,
    threads: AtomicUsize,
}

impl Fake {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            ready: AtomicBool::new(true),
            saved: Mutex::new(None),
            others: Mutex::new(Vec::new()),
            sizes: Mutex::new(HashMap::new()),
            make: Mutex::new(Arc::new(|_| Ok(()))),
            search: Mutex::new(Arc::new(|_, _| Ok(None))),
            clear_fails: AtomicBool::new(false),
            unreadable: AtomicBool::new(false),
            cleared: AtomicUsize::new(0),
            pruned: Mutex::new(Vec::new()),
            threads: AtomicUsize::new(0),
        })
    }

    fn identity(&self, path: &Path) -> EpisodeIdentity {
        let size = self.sizes.lock().unwrap().get(path).copied().unwrap_or(1);
        EpisodeIdentity(path.to_path_buf(), size, 0)
    }

    fn set_search(
        &self,
        f: impl Fn(&Path, &Arc<AtomicBool>) -> Result<Option<Found>, IntroError> + Send + Sync + 'static,
    ) {
        *self.search.lock().unwrap() = Arc::new(f);
    }

    fn set_make(
        &self,
        f: impl Fn(&Arc<AtomicBool>) -> Result<(), IntroError> + Send + Sync + 'static,
    ) {
        *self.make.lock().unwrap() = Arc::new(f);
    }

    fn set_others(&self, names: &[&str]) {
        *self.others.lock().unwrap() = names.iter().map(PathBuf::from).collect();
    }
}

impl IntroScanner for Fake {
    fn ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }

    fn thread_start(&self) {
        self.threads.fetch_add(1, Ordering::SeqCst);
    }

    fn load_mark(&self, _folder: &Path) -> Option<IntroMark> {
        if self.unreadable.load(Ordering::SeqCst) {
            return None;
        }
        self.saved.lock().unwrap().clone()
    }

    fn mark_absent(&self, _folder: &Path) -> bool {
        !self.unreadable.load(Ordering::SeqCst) && self.saved.lock().unwrap().is_none()
    }

    fn make_mark(
        &self,
        path: &Path,
        (start, end): (f64, f64),
        _info: &MarkInfo,
        stop: &Arc<AtomicBool>,
    ) -> Result<(IntroMark, EpisodeIdentity, Found), IntroError> {
        let make = self.make.lock().unwrap().clone();
        make(stop)?;
        *self.saved.lock().unwrap() = Some(mark("m1"));
        let found = Found {
            start,
            end,
            votes: 0,
            partial: false,
        };
        Ok((mark("m1"), self.identity(path), found))
    }

    fn search(
        &self,
        media: &Path,
        _mark: &IntroMark,
        stop: &Arc<AtomicBool>,
    ) -> Result<(EpisodeIdentity, Option<Found>), IntroError> {
        let search = self.search.lock().unwrap().clone();
        // The identity is read before the search, as the real one is.
        let episode = self.identity(media);
        let found = search(media, stop)?;
        Ok((episode, found))
    }

    fn identity(&self, path: &Path) -> Result<EpisodeIdentity, IntroError> {
        Ok(Fake::identity(self, path))
    }

    fn others(&self, _path: &Path) -> Vec<PathBuf> {
        self.others.lock().unwrap().clone()
    }

    fn clear_mark(&self, _folder: &Path) -> Result<(), IntroError> {
        if self.clear_fails.load(Ordering::SeqCst) {
            return Err(IntroError::Store("locked".into()));
        }
        self.cleared.fetch_add(1, Ordering::SeqCst);
        *self.saved.lock().unwrap() = None;
        Ok(())
    }

    fn prune(&self, folder: &Path) {
        self.pruned.lock().unwrap().push(folder.to_path_buf());
    }
}

/// What the app saw: the report and whether the marking / lookup slots were free when it ran.
type Seen = (IntroReport, bool);

/// A session whose callback calls back into it (so a lock held while reporting would hang) and
/// records whether a scan was still going at that moment.
fn setup(fake: &Arc<Fake>) -> (IntroSession, Receiver<Seen>) {
    setup_with(fake, false)
}

/// `panic_on_marked`: the callback panics on the first `Marked` it gets.
fn setup_with(fake: &Arc<Fake>, panic_on_marked: bool) -> (IntroSession, Receiver<Seen>) {
    let panic_once = AtomicBool::new(panic_on_marked);
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let cell: Arc<OnceLock<IntroSession>> = Arc::new(OnceLock::new());
    let seen = Arc::clone(&cell);
    let report: IntroReporter = Arc::new(move |report| {
        let session = seen.get().unwrap();
        if matches!(report, IntroReport::Marked { .. }) && panic_once.swap(false, Ordering::SeqCst)
        {
            panic!("the app's callback broke down");
        }
        let scanning = session.is_scanning();
        let _ = session.known_result(Path::new("/show/x.mkv"));
        tx.lock().unwrap().send((report, scanning)).unwrap();
    });
    let session = IntroSession::new(Arc::clone(fake) as Arc<dyn IntroScanner>, report);
    cell.set(session.clone()).ok().unwrap();
    (session, rx)
}

fn next(rx: &Receiver<Seen>) -> Seen {
    rx.recv_timeout(WAIT).expect("a report")
}

fn silent(rx: &Receiver<Seen>) {
    std::thread::sleep(Duration::from_millis(80));
    assert!(rx.try_recv().is_err(), "nothing should be reported");
}

fn ep() -> PathBuf {
    PathBuf::from("/show/e1.mkv")
}

#[test]
fn a_mark_is_made_then_the_other_episodes_are_searched_and_the_end_is_told() {
    let fake = Fake::new();
    fake.set_others(&["/show/e2.mkv", "/show/e3.mkv"]);
    fake.set_search(|p, _| Ok((p == Path::new("/show/e2.mkv")).then(|| found(10.0))));
    let (session, rx) = setup(&fake);
    session.set_folder(Some("/show".into()));
    let run = session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();

    let (report, _) = next(&rx);
    let IntroReport::Marked {
        run: r,
        path,
        found: f,
        hashes,
    } = report
    else {
        panic!("{report:?}")
    };
    assert_eq!((r, path, hashes), (run, ep(), 100));
    assert_eq!((f.start, f.end), (30.0, 60.0));
    let (report, _) = next(&rx);
    assert!(
        matches!(report, IntroReport::Searched { found: Some(_), ref path, .. } if path == Path::new("/show/e2.mkv"))
    );
    let (report, _) = next(&rx);
    assert!(matches!(report, IntroReport::Searched { found: None, .. }));
    let (report, scanning) = next(&rx);
    assert_eq!(
        report,
        IntroReport::ScanDone {
            run,
            found: 1,
            total: 2
        }
    );
    assert!(!scanning, "the slot is free before the end is reported");
    assert!(!session.is_scanning());
    assert!(session.has_mark());
    // Everything searched is known without reading a disk, the marked file included.
    assert_eq!(
        session.known_result(Path::new("/show/e2.mkv")),
        Some(Some(found(10.0)))
    );
    assert_eq!(session.known_result(Path::new("/show/e3.mkv")), Some(None));
    assert_eq!(
        session.known_result(&ep()).flatten().map(|f| f.end),
        Some(60.0)
    );
    assert_eq!(session.known_result(Path::new("/show/e9.mkv")), None);
}

#[test]
fn a_failed_mark_is_told_with_its_error_and_frees_the_slot_first() {
    let fake = Fake::new();
    fake.set_make(|_| Err(IntroError::TooQuiet));
    let (session, rx) = setup(&fake);
    session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    let (report, scanning) = next(&rx);
    assert!(matches!(
        report,
        IntroReport::MarkFailed {
            error: IntroError::TooQuiet,
            ..
        }
    ));
    assert!(!scanning);
    assert!(!session.has_mark());
    silent(&rx);
}

#[test]
fn a_panic_in_the_marking_ends_the_run_with_a_failure_and_frees_the_slot() {
    let fake = Fake::new();
    fake.set_make(|_| panic!("decoder blew up"));
    let (session, rx) = setup(&fake);
    session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    let (report, scanning) = next(&rx);
    assert!(
        matches!(report, IntroReport::MarkFailed { .. }),
        "{report:?}"
    );
    assert!(!scanning);
    assert!(!session.is_scanning());
    // The next mark starts normally.
    fake.set_make(|_| Ok(()));
    session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    assert!(matches!(next(&rx).0, IntroReport::Marked { .. }));
}

#[test]
fn a_panic_in_a_search_of_the_scan_ends_it_with_a_failure_and_frees_the_slot() {
    let fake = Fake::new();
    fake.set_others(&["/show/e2.mkv"]);
    fake.set_search(|_, _| panic!("search blew up"));
    let (session, rx) = setup(&fake);
    session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    assert!(matches!(next(&rx).0, IntroReport::Marked { .. }));
    let (report, scanning) = next(&rx);
    assert!(
        matches!(report, IntroReport::MarkFailed { .. }),
        "{report:?}"
    );
    assert!(!scanning);
    assert!(!session.is_scanning());
    silent(&rx);
}

#[test]
fn a_failed_search_of_one_file_does_not_stop_the_scan() {
    let fake = Fake::new();
    fake.set_others(&["/show/e2.mkv", "/show/e3.mkv"]);
    fake.set_search(|p, _| {
        if p == Path::new("/show/e2.mkv") {
            Err(IntroError::Audio("unreadable".into()))
        } else {
            Ok(Some(found(5.0)))
        }
    });
    let (session, rx) = setup(&fake);
    session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    assert!(matches!(next(&rx).0, IntroReport::Marked { .. }));
    assert!(matches!(next(&rx).0, IntroReport::Searched { .. }));
    assert!(matches!(
        next(&rx).0,
        IntroReport::ScanDone {
            found: 1,
            total: 2,
            ..
        }
    ));
}

#[test]
fn cancelling_in_the_middle_of_a_search_reports_and_records_nothing_more() {
    let fake = Fake::new();
    let gate = Arc::new(Gate::default());
    fake.set_others(&["/show/e2.mkv"]);
    let g = Arc::clone(&gate);
    fake.set_search(move |_, stop| g.pass(stop).map(|()| Some(found(1.0))));
    let (session, rx) = setup(&fake);
    session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    assert!(matches!(next(&rx).0, IntroReport::Marked { .. }));
    gate.wait_entered(1);
    session.stop_all();
    assert!(!session.is_scanning());
    gate.open();
    silent(&rx);
    assert_eq!(session.known_result(Path::new("/show/e2.mkv")), None);
}

#[test]
fn a_new_mark_replaces_the_running_scan_and_the_old_runs_late_answer_is_dropped() {
    let fake = Fake::new();
    let gate = Arc::new(Gate::default());
    fake.set_others(&["/show/e2.mkv"]);
    let g = Arc::clone(&gate);
    // The first search ignores the stop and answers late, as a worker that finishes just after.
    let late = Arc::new(AtomicBool::new(true));
    let l = Arc::clone(&late);
    let finished = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&finished);
    fake.set_search(move |_, _| {
        if l.swap(false, Ordering::SeqCst) {
            g.entered.fetch_add(1, Ordering::SeqCst);
            let until = Instant::now() + WAIT;
            while !*g.open.lock().unwrap() {
                assert!(Instant::now() < until);
                std::thread::sleep(Duration::from_millis(2));
            }
            done.store(true, Ordering::SeqCst);
            Ok(Some(found(99.0)))
        } else {
            Ok(None)
        }
    });
    let (session, rx) = setup(&fake);
    let first = session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    assert!(matches!(next(&rx).0, IntroReport::Marked { run, .. } if run == first));
    gate.wait_entered(1);
    let second = session.mark_range(&ep(), 40.0, 70.0, info()).unwrap();
    assert!(second > first);
    // Its marking reports first; the old worker is still inside its search.
    assert!(matches!(next(&rx).0, IntroReport::Marked { run, .. } if run == second));
    gate.open();
    wait_until("the old search to end", || finished.load(Ordering::SeqCst));
    let mut seen = Vec::new();
    while let Ok((report, _)) = rx.recv_timeout(Duration::from_millis(200)) {
        seen.push(report);
    }
    assert!(
        seen.iter().all(|r| !matches!(
            r,
            IntroReport::Searched { run, .. } | IntroReport::ScanDone { run, .. } if *run == first
        )),
        "{seen:?}"
    );
    assert_ne!(
        session.known_result(Path::new("/show/e2.mkv")),
        Some(Some(found(99.0)))
    );
}

#[test]
fn a_lookup_while_the_scan_runs_is_deferred_and_a_known_answer_needs_no_worker() {
    let fake = Fake::new();
    let gate = Arc::new(Gate::default());
    fake.set_others(&["/show/e2.mkv"]);
    let g = Arc::clone(&gate);
    fake.set_search(move |_, stop| g.pass(stop).map(|()| Some(found(7.0))));
    let (session, rx) = setup(&fake);
    session.set_folder(Some("/show".into()));
    session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    assert!(matches!(next(&rx).0, IntroReport::Marked { .. }));
    let e2 = Path::new("/show/e2.mkv");
    assert_eq!(session.lookup(e2, true), LookupStart::Deferred);
    gate.open();
    assert!(matches!(next(&rx).0, IntroReport::Searched { .. }));
    assert!(matches!(next(&rx).0, IntroReport::ScanDone { .. }));
    assert_eq!(
        session.lookup(e2, true),
        LookupStart::Known(Some(found(7.0)))
    );
    silent(&rx);
}

#[test]
fn a_lookup_uses_the_kept_mark_and_reports_the_answer_for_its_file() {
    let fake = Fake::new();
    *fake.saved.lock().unwrap() = Some(mark("kept"));
    fake.set_search(|_, _| Ok(Some(found(3.0))));
    let (session, rx) = setup(&fake);
    let file = PathBuf::from("/show/e4.mkv");
    let LookupStart::Started(run) = session.lookup(&file, true) else {
        panic!("not started")
    };
    let (report, _) = next(&rx);
    assert!(
        matches!(report, IntroReport::Searched { run: r, ref path, found: Some(_), .. } if r == run && *path == file)
    );
    assert_eq!(session.known_result(&file), Some(Some(found(3.0))));
    assert_eq!(
        session.mark().map(|m| m.id.clone()).as_deref(),
        Some("kept")
    );
}

#[test]
fn a_folder_without_a_mark_or_a_failed_search_reports_no_mark_and_frees_the_slot() {
    let fake = Fake::new();
    let (session, rx) = setup(&fake);
    let file = PathBuf::from("/show/e4.mkv");
    session.lookup(&file, true);
    assert!(matches!(next(&rx).0, IntroReport::NoMark { ref path, .. } if *path == file));
    // A mark that cannot be searched with is the same to the user.
    *fake.saved.lock().unwrap() = Some(mark("kept"));
    fake.set_search(|_, _| Err(IntroError::Audio("bad".into())));
    session.lookup(&file, true);
    assert!(matches!(next(&rx).0, IntroReport::NoMark { .. }));
    // And a panic.
    fake.set_search(|_, _| panic!("boom"));
    assert!(matches!(
        session.lookup(&file, true),
        LookupStart::Started(_)
    ));
    assert!(matches!(next(&rx).0, IntroReport::NoMark { .. }));
    // The slot is free: another lookup starts.
    fake.set_search(|_, _| Ok(None));
    assert!(matches!(
        session.lookup(&file, true),
        LookupStart::Started(_)
    ));
    assert!(matches!(next(&rx).0, IntroReport::Searched { .. }));
}

#[test]
fn a_lookup_for_an_earlier_file_is_never_applied_after_another_file_opened() {
    let fake = Fake::new();
    *fake.saved.lock().unwrap() = Some(mark("kept"));
    let gate = Arc::new(Gate::default());
    let g = Arc::clone(&gate);
    // The search of the first file does not notice the stop and answers after the second began.
    let finished = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&finished);
    fake.set_search(move |p, _| {
        if p == Path::new("/show/a.mkv") {
            g.entered.fetch_add(1, Ordering::SeqCst);
            let until = Instant::now() + WAIT;
            while !*g.open.lock().unwrap() {
                assert!(Instant::now() < until);
                std::thread::sleep(Duration::from_millis(2));
            }
            done.store(true, Ordering::SeqCst);
            Ok(Some(found(1.0)))
        } else {
            Ok(Some(found(2.0)))
        }
    });
    let (session, rx) = setup(&fake);
    let (a, b) = (Path::new("/show/a.mkv"), Path::new("/show/b.mkv"));
    assert!(matches!(session.lookup(a, true), LookupStart::Started(_)));
    gate.wait_entered(1);
    session.stop_lookup();
    assert!(matches!(session.lookup(b, true), LookupStart::Started(_)));
    let (report, _) = next(&rx);
    assert!(matches!(report, IntroReport::Searched { ref path, .. } if path == b));
    gate.open();
    wait_until("the old lookup to end", || finished.load(Ordering::SeqCst));
    silent(&rx);
    assert_eq!(session.known_result(a), None);
    assert_eq!(session.known_result(b), Some(Some(found(2.0))));
}

#[test]
fn a_file_replaced_in_place_misses_once_it_opens_again() {
    let fake = Fake::new();
    *fake.saved.lock().unwrap() = Some(mark("kept"));
    fake.set_search(|_, _| Ok(Some(found(3.0))));
    let (session, rx) = setup(&fake);
    let file = Path::new("/show/e4.mkv");
    session.lookup(file, true);
    next(&rx);
    assert_eq!(session.known_result(file), Some(Some(found(3.0))));
    // It opens again: the old identity is forgotten, so the answer is searched anew.
    fake.sizes.lock().unwrap().insert(file.to_path_buf(), 2);
    fake.set_search(|_, _| Ok(None));
    session.forget_identity(file);
    assert_eq!(session.known_result(file), None);
    assert!(matches!(
        session.lookup(file, true),
        LookupStart::Started(_)
    ));
    next(&rx);
    assert_eq!(session.known_result(file), Some(None));
}

#[test]
fn another_folder_stops_every_run_and_drops_what_was_learnt_and_the_same_folder_does_not() {
    let fake = Fake::new();
    let gate = Arc::new(Gate::default());
    fake.set_others(&["/show/e2.mkv"]);
    let g = Arc::clone(&gate);
    fake.set_search(move |_, stop| g.pass(stop).map(|()| None));
    let (session, rx) = setup(&fake);
    session.set_folder(Some("/show".into()));
    session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    assert!(matches!(next(&rx).0, IntroReport::Marked { .. }));
    gate.wait_entered(1);
    session.set_folder(Some("/show".into()));
    assert!(session.is_scanning());
    session.set_folder(Some("/other".into()));
    assert!(!session.is_scanning());
    assert!(!session.has_mark());
    assert_eq!(session.known_result(&ep()), None);
    gate.open();
    silent(&rx);
}

#[test]
fn close_stops_everything_and_forgets_the_start_marked() {
    let fake = Fake::new();
    let (session, _rx) = setup(&fake);
    session.set_start(&ep(), 10.0);
    assert_eq!(session.pending_start(&ep()), Some(10.0));
    assert_eq!(session.pending_start(Path::new("/show/e2.mkv")), None);
    session.close();
    assert_eq!(session.pending_start(&ep()), None);
}

#[test]
fn the_end_needs_a_start_in_the_same_file_and_a_stretch_of_allowed_length() {
    let fake = Fake::new();
    let (session, rx) = setup(&fake);
    assert_eq!(
        session.finish_mark(&ep(), 60.0, info()),
        Err(MarkRefusal::NoStart)
    );
    session.set_start(&ep(), 10.0);
    assert_eq!(
        session.finish_mark(Path::new("/show/e2.mkv"), 60.0, info()),
        Err(MarkRefusal::NoStart)
    );
    assert_eq!(
        session.finish_mark(&ep(), 12.0, info()),
        Err(MarkRefusal::BadRange)
    );
    assert_eq!(
        session.finish_mark(&ep(), 10.0 + MAX_MARK_SECONDS + 1.0, info()),
        Err(MarkRefusal::BadRange)
    );
    // A refusal keeps the start; a good end uses it up.
    assert_eq!(session.pending_start(&ep()), Some(10.0));
    assert!(session.finish_mark(&ep(), 60.0, info()).is_ok());
    assert_eq!(session.pending_start(&ep()), None);
    assert!(matches!(next(&rx).0, IntroReport::Marked { .. }));
}

#[test]
fn without_ffmpeg_nothing_starts() {
    let fake = Fake::new();
    fake.ready.store(false, Ordering::SeqCst);
    let (session, _rx) = setup(&fake);
    assert_eq!(
        session.mark_range(&ep(), 30.0, 60.0, info()),
        Err(MarkRefusal::Unavailable)
    );
    assert_eq!(session.lookup(&ep(), true), LookupStart::Unavailable);
    assert!(!session.is_scanning());
}

#[test]
fn forgetting_clears_the_state_stops_the_runs_and_prunes_on_a_thread() {
    let fake = Fake::new();
    let gate = Arc::new(Gate::default());
    fake.set_others(&["/show/e2.mkv"]);
    let g = Arc::clone(&gate);
    fake.set_search(move |_, stop| g.pass(stop).map(|()| None));
    let (session, rx) = setup(&fake);
    session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    assert!(matches!(next(&rx).0, IntroReport::Marked { .. }));
    gate.wait_entered(1);
    assert_eq!(session.clear(Path::new("/show")), ClearOutcome::Cleared);
    assert!(!session.is_scanning() && !session.has_mark());
    assert_eq!(fake.cleared.load(Ordering::SeqCst), 1);
    wait_until("the prune", || !fake.pruned.lock().unwrap().is_empty());
    assert_eq!(*fake.pruned.lock().unwrap(), vec![PathBuf::from("/show")]);
    gate.open();
    silent(&rx);
}

#[test]
fn a_failed_forget_keeps_the_mark_and_takes_the_saved_one_when_it_differs() {
    let fake = Fake::new();
    fake.clear_fails.store(true, Ordering::SeqCst);
    let (session, _rx) = setup(&fake);
    let folder = Path::new("/show");
    // Nothing saved: nothing to restore.
    assert_eq!(
        session.clear(folder),
        ClearOutcome::Failed {
            mark_changed: false
        }
    );
    *fake.saved.lock().unwrap() = Some(mark("old"));
    assert_eq!(
        session.clear(folder),
        ClearOutcome::Failed { mark_changed: true }
    );
    assert_eq!(session.mark().map(|m| m.id.clone()).as_deref(), Some("old"));
    // The same mark again changes nothing, and the answers kept stay.
    assert_eq!(
        session.clear(folder),
        ClearOutcome::Failed {
            mark_changed: false
        }
    );
    assert!(fake.pruned.lock().unwrap().is_empty());
}

#[test]
fn every_thread_the_session_starts_runs_the_scanner_hook_first() {
    let fake = Fake::new();
    let (session, rx) = setup(&fake);
    session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    next(&rx);
    next(&rx);
    session.lookup(Path::new("/show/e2.mkv"), true);
    session.clear(Path::new("/show"));
    wait_until("the prune thread", || {
        fake.threads.load(Ordering::SeqCst) >= 2
    });
}

#[test]
fn a_report_that_waited_is_live_only_until_its_run_is_cancelled() {
    let fake = Fake::new();
    let (session, rx) = setup(&fake);
    session.set_folder(Some("/show".into()));
    let run = session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    assert!(matches!(next(&rx).0, IntroReport::Marked { .. }));
    assert!(matches!(next(&rx).0, IntroReport::ScanDone { .. }));
    // Ended, but not cancelled: its reports are still the current ones.
    assert!(session.is_live(run));
    assert!(!session.is_live(0));
    session.stop_all();
    assert!(!session.is_live(run));
    let LookupStart::Started(look) = session.lookup(Path::new("/show/e2.mkv"), true) else {
        panic!("not started")
    };
    assert!(session.is_live(look));
    session.stop_lookup();
    assert!(!session.is_live(look));
}

#[test]
fn a_file_replaced_between_its_search_and_the_report_gets_no_answer() {
    let fake = Fake::new();
    *fake.saved.lock().unwrap() = Some(mark("kept"));
    let changer = Arc::clone(&fake);
    fake.set_search(move |p, _| {
        // The file is replaced right after it was read for the search.
        let identity = changer.identity(p);
        let found = Some(found(4.0));
        changer
            .sizes
            .lock()
            .unwrap()
            .insert(p.to_path_buf(), identity.1 + 1);
        Ok(found)
    });
    let (session, rx) = setup(&fake);
    let file = Path::new("/show/e4.mkv");
    session.lookup(file, true);
    assert!(matches!(next(&rx).0, IntroReport::NoMark { .. }));
    assert_eq!(session.known_result(file), None);
    // The failed answer does not drop the mark.
    assert!(session.mark().is_some());
}

#[test]
fn a_replaced_file_in_the_scan_is_skipped_without_a_report() {
    let fake = Fake::new();
    fake.set_others(&["/show/e2.mkv", "/show/e3.mkv"]);
    let changer = Arc::clone(&fake);
    fake.set_search(move |p, _| {
        if p == Path::new("/show/e2.mkv") {
            let size = changer.identity(p).1;
            changer
                .sizes
                .lock()
                .unwrap()
                .insert(p.to_path_buf(), size + 1);
        }
        Ok(Some(found(1.0)))
    });
    let (session, rx) = setup(&fake);
    session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    assert!(matches!(next(&rx).0, IntroReport::Marked { .. }));
    let (report, _) = next(&rx);
    assert!(
        matches!(report, IntroReport::Searched { ref path, .. } if path == Path::new("/show/e3.mkv"))
    );
    assert!(matches!(
        next(&rx).0,
        IntroReport::ScanDone { total: 2, .. }
    ));
    assert_eq!(session.known_result(Path::new("/show/e2.mkv")), None);
}

#[test]
fn a_mark_replaced_in_another_window_is_seen_and_old_answers_are_not_served() {
    let fake = Fake::new();
    *fake.saved.lock().unwrap() = Some(mark("a"));
    fake.set_search(|_, _| Ok(Some(found(3.0))));
    let (session, rx) = setup(&fake);
    let file = Path::new("/show/e4.mkv");
    session.lookup(file, false);
    next(&rx);
    assert_eq!(session.known_result(file), Some(Some(found(3.0))));
    *fake.saved.lock().unwrap() = Some(mark("b"));
    fake.set_search(|_, _| Ok(None));
    session.lookup(file, false);
    assert!(matches!(
        next(&rx).0,
        IntroReport::Searched { found: None, .. }
    ));
    assert_eq!(session.mark().map(|m| m.id.clone()).as_deref(), Some("b"));
    assert_eq!(session.known_result(file), Some(None));
}

#[test]
fn a_mark_forgotten_in_another_window_is_seen_but_a_failed_search_keeps_the_mark() {
    let fake = Fake::new();
    *fake.saved.lock().unwrap() = Some(mark("a"));
    let (session, rx) = setup(&fake);
    let file = Path::new("/show/e4.mkv");
    session.lookup(file, false);
    next(&rx);
    assert!(session.has_mark());
    // A search that fails reports NoMark but the series keeps its mark.
    fake.set_search(|_, _| Err(IntroError::Audio("bad".into())));
    session.lookup(file, false);
    assert!(matches!(next(&rx).0, IntroReport::NoMark { .. }));
    assert_eq!(session.mark().map(|m| m.id.clone()).as_deref(), Some("a"));
    // Forgotten elsewhere: the next lookup finds nothing kept.
    *fake.saved.lock().unwrap() = None;
    session.lookup(file, false);
    assert!(matches!(next(&rx).0, IntroReport::NoMark { .. }));
    assert!(!session.has_mark());
    assert_eq!(session.known_result(file), None);
}

#[test]
fn an_answer_for_another_mark_id_is_not_recorded() {
    let mut st = State {
        mark: Some(Arc::new(mark("b"))),
        ..State::default()
    };
    let episode = EpisodeIdentity(PathBuf::from("/show/e1.mkv"), 1, 0);
    let path = Path::new("/show/e1.mkv");
    assert!(!st.record(path, &episode, "a", Some(found(1.0))));
    assert!(st.known_result(path).is_none());
    assert!(st.record(path, &episode, "b", Some(found(2.0))));
    assert_eq!(st.known_result(path), Some(Some(found(2.0))));
    st.mark = None;
    assert!(!st.record(path, &episode, "b", None));
}

#[test]
fn run_numbers_are_unique_across_sessions() {
    let fake = Fake::new();
    let (one, rx_one) = setup(&fake);
    let (two, rx_two) = setup(&fake);
    let a = one.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    let b = two.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    assert_ne!(a, b);
    next(&rx_one);
    next(&rx_two);
    // A late report of a closed session is not live in the other one.
    assert!(one.is_live(a) && !two.is_live(a));
}

#[test]
fn a_panic_in_the_start_callback_frees_the_slot_and_ends_the_run_with_a_failure() {
    let fake = Fake::new();
    let (session, rx) = setup_with(&fake, true);
    session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    let (report, scanning) = next(&rx);
    assert!(
        matches!(report, IntroReport::MarkFailed { .. }),
        "{report:?}"
    );
    assert!(!scanning);
    assert!(!session.is_scanning());
    session.mark_range(&ep(), 30.0, 60.0, info()).unwrap();
    assert!(matches!(next(&rx).0, IntroReport::Marked { .. }));
}

#[test]
fn ffmpeg_installed_while_the_app_runs_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = dir.path().join("ffmpeg");
    let path = wanted.clone();
    let scanner = DiskScanner::new(dir.path().join("intro"), move || Some(path.clone()));
    assert!(!scanner.ready());
    std::fs::write(&wanted, b"").unwrap();
    assert!(scanner.ready());
}

#[test]
fn a_mark_that_cannot_be_read_is_not_a_mark_that_is_gone() {
    let fake = Fake::new();
    *fake.saved.lock().unwrap() = Some(mark("a"));
    fake.set_search(|_, _| Ok(Some(found(3.0))));
    let (session, rx) = setup(&fake);
    let file = Path::new("/show/e4.mkv");
    session.lookup(file, false);
    next(&rx);
    // A read error: the mark in memory stays, and is searched with.
    fake.unreadable.store(true, Ordering::SeqCst);
    session.lookup(file, false);
    assert!(matches!(
        next(&rx).0,
        IntroReport::Searched { found: Some(_), .. }
    ));
    assert_eq!(session.mark().map(|m| m.id.clone()).as_deref(), Some("a"));
    // Really gone: the mark in memory goes too.
    fake.unreadable.store(false, Ordering::SeqCst);
    *fake.saved.lock().unwrap() = None;
    session.lookup(file, false);
    assert!(matches!(next(&rx).0, IntroReport::NoMark { .. }));
    assert!(session.mark().is_none());
}
