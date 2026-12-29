use std::fs;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::*;
use crate::cast::media::{AudioCodec, AudioStream, CastMedia, Container};
use crate::common::test_folder::{Last, TestFolder};
use crate::convert::batch::Unmade;
use crate::convert::plan::Task;
use crate::convert::read::{AudioFacts, MediaFacts, VideoFacts};
use crate::convert::{Format, Reader, libmpv};
use crate::engine::mpv::MpvLib;
use crate::media::encoders::{HwEncoder, HwSupport, OutVideo};
use crate::panels::convert::Outcome;

/// A second of sound with two chapters, so that a WAV of it has a loss to report.
const SONG: &[u8] = include_bytes!("../../../tests/fixtures/convert/chapters.m4a");
const LONGEST: Duration = Duration::from_secs(30);

/// A writer that makes every file, except: sources named `wait` last until a cancel, one named
/// `full` fills the disk, one named `unplug` takes the folder written into away, and nothing can be
/// written into a folder named `locked`.
#[derive(Default)]
struct Fake {
    /// Asking what can be written lasts until this is opened.
    gate: Option<Arc<(Mutex<bool>, Condvar)>>,
    /// Told of each file the writer starts on.
    started: Mutex<Option<Sender<PathBuf>>>,
    held: Arc<Held>,
    /// The build writes videos too.
    videos: bool,
    card: Arc<Card>,
}

/// The graphics card of a [`Fake`]: what it encodes, a gate that holds the answer, and how many
/// times it was asked about.
#[derive(Default)]
struct Card {
    /// Instead of [`CARD`].
    encodes: Mutex<Option<EncoderCaps>>,
    held: Mutex<bool>,
    opened: Condvar,
    asked: AtomicUsize,
}

impl Card {
    fn answers(&self, encodes: EncoderCaps) {
        *lock(&self.encodes) = Some(encodes);
    }

    fn hold(&self) {
        *lock(&self.held) = true;
    }

    fn open(&self) {
        *lock(&self.held) = false;
        self.opened.notify_all();
    }
}

/// What a folder named `r-…` when it is resolved, or `c-…` when it is checked, waits for: a disk
/// that does not answer until the test opens it.
#[derive(Default)]
struct Held {
    open: Mutex<HashSet<String>>,
    opened: Condvar,
    /// The folders that were asked about and held.
    asked: Mutex<Vec<String>>,
    /// The threads that asked about a folder.
    threads: Mutex<HashSet<thread::ThreadId>>,
    /// The test has ended: every disk answers.
    over: AtomicBool,
}

impl Held {
    fn wait(&self, prefix: &str, folder: &Path) {
        lock(&self.threads).insert(thread::current().id());
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        if !name.starts_with(prefix) {
            return;
        }
        lock(&self.asked).push(name.to_string());
        let open = lock(&self.open);
        let _ = self.opened.wait_timeout_while(open, LONGEST, |open| {
            !open.contains(name.as_ref()) && !self.over.load(Ordering::SeqCst)
        });
    }

    /// Waits until `count` folders have been asked about and held.
    fn asked(&self, count: usize) {
        let deadline = Instant::now() + LONGEST;
        while lock(&self.asked).len() < count {
            assert!(Instant::now() < deadline, "not asked");
            thread::yield_now();
        }
    }

    fn close(&self, name: &str) {
        lock(&self.open).remove(name);
    }

    fn open(&self, name: &str) {
        lock(&self.open).insert(name.to_string());
        self.opened.notify_all();
    }

    fn open_all(&self) {
        // Under the lock, so that no thread misses it between a look and its wait.
        let _open = lock(&self.open);
        self.over.store(true, Ordering::SeqCst);
        self.opened.notify_all();
    }
}

/// A card with every encoder.
const CARD: EncoderCaps = EncoderCaps::new(HwSupport::FULL, HwSupport::NONE, HwSupport::NONE);

impl Writer for Fake {
    fn capabilities(&self) -> Result<Capabilities, Failure> {
        if let Some(gate) = &self.gate {
            let open = lock(&gate.0);
            let _ = gate.1.wait_timeout_while(open, LONGEST, |open| !*open);
        }
        let mut encoders = " A....D pcm_s16le x\n A....D pcm_s24le x\n".to_string();
        let mut muxers = "  E  wav x\n".to_string();
        if self.videos {
            encoders += " A....D aac x\n";
            muxers += "  E  mp4 x\n  E  matroska x\n";
        }
        Ok(Capabilities::from_lists(&encoders, &muxers))
    }

    fn encoders(&self, cancel: &AtomicBool) -> Result<EncoderCaps, Failure> {
        let card = &self.card;
        card.asked.fetch_add(1, Ordering::SeqCst);
        let deadline = Instant::now() + LONGEST;
        while *lock(&card.held) && !cancel.load(Ordering::SeqCst) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(2));
        }
        Ok(lock(&card.encodes).unwrap_or(CARD))
    }

    fn encodes(&self, case: ProbeCase, _: &AtomicBool) -> Result<bool, Failure> {
        Ok(case.ten_bit)
    }

    fn can_write(&self, folder: &Path, chosen: bool) -> bool {
        self.held.wait("c-", folder);
        // Made-up folders take files too.
        let writable = !folder.exists() || crate::common::util::is_writable(folder);
        (!chosen || folder.is_dir()) && writable
    }

    fn resolve(&self, folder: &Path) -> PathBuf {
        self.held.wait("r-", folder);
        canonical(folder)
    }

    fn write(
        &self,
        _task: &Task,
        source: &Path,
        output: &Path,
        cancel: &AtomicBool,
        _on_time: &(dyn Fn(f64) + Sync),
    ) -> Result<Vec<Loss>, Unmade> {
        if let Some(started) = lock(&self.started).as_ref() {
            let _ = started.send(source.to_path_buf());
        }
        if output.parent().is_some_and(|dir| dir.ends_with("locked")) {
            return Err(Failure::CannotWrite.into());
        }
        fs::write(output, b"part").unwrap();
        if source.file_stem().is_some_and(|stem| stem == "full") {
            return Err(Failure::DiskFull.into());
        }
        if source.file_stem().is_some_and(|stem| stem == "unplug") {
            fs::remove_dir_all(output.parent().unwrap()).unwrap();
            return Err(Failure::Tool("cannot write".into()).into());
        }
        if source.file_stem().is_some_and(|stem| stem == "wait") {
            let deadline = Instant::now() + LONGEST;
            while !cancel.load(Ordering::SeqCst) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(2));
            }
            return Err(Failure::Cancelled.into());
        }
        fs::write(output, b"made").unwrap();
        Ok(Vec::new())
    }
}

/// A session, a folder of sources and what wakes the application.
struct Bench {
    session: Session,
    // What follows is dropped in this order: the threads of the session end before its folders go.
    _opening: Opening,
    tools: Last<Tools>,
    dir: TestFolder,
    cache: TestFolder,
    woken: Receiver<()>,
    notices: Vec<Notice>,
}

/// Lets the threads that a disk holds end, when dropped.
struct Opening(Arc<Held>);

impl Drop for Opening {
    fn drop(&mut self) {
        self.0.open_all();
    }
}

impl Bench {
    fn new(fake: Fake, saved: Saved, mpv: Option<Arc<MpvLib>>) -> Bench {
        let cache = TestFolder::new();
        let opening = Opening(Arc::clone(&fake.held));
        let tools = Tools {
            ffmpeg: None,
            mpv,
            cache_dir: cache.path().to_path_buf(),
        };
        let mut session =
            Session::new_with(Arc::new(fake), Limits::for_processors(1), tools, saved);
        let (wake, woken) = channel();
        session.set_waker(move || {
            let _ = wake.send(());
        });
        session.poll();
        Bench {
            tools: Last(Arc::clone(&session.shared.tools)),
            session,
            _opening: opening,
            dir: TestFolder::new(),
            cache,
            woken,
            notices: Vec::new(),
        }
    }

    /// A bench whose session knows what can be written.
    fn ready(mpv: Option<Arc<MpvLib>>) -> Bench {
        let mut bench = Bench::new(Fake::default(), Saved::default(), mpv);
        bench.until(|view| view.ready);
        bench
    }

    /// Polls, each time the application is woken, until the view is as wanted.
    fn until(&mut self, wanted: impl Fn(&View) -> bool) -> View {
        let deadline = Instant::now() + LONGEST;
        loop {
            self.notices.extend(self.session.poll());
            let view = self.session.view();
            if wanted(&view) {
                return view;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "still {view:?}");
            let _ = self
                .woken
                .recv_timeout(left.min(Duration::from_millis(100)));
        }
    }

    /// Waits until nothing is being listed, resolved or checked.
    fn settle(&mut self) -> View {
        self.until(|view| !view.scanning)
    }

    /// Starts, and waits for what the destination check says.
    fn start(&mut self) -> Start {
        self.settle();
        match self.session.start() {
            Start::Checking => {
                let view = self.until(|view| !view.scanning);
                if view.needs_folder {
                    Start::NeedsFolder
                } else {
                    Start::Started
                }
            }
            other => other,
        }
    }
    /// Where the check under way leaves its answers.
    fn answers(&self) -> Arc<reading::Asking<bool>> {
        self.session.checking.as_ref().unwrap().call.watch()
    }

    fn done(&mut self) -> Summary {
        let view = self.until(|view| matches!(view.phase, Phase::Done(_)));
        match view.phase {
            Phase::Done(summary) => summary,
            _ => unreachable!(),
        }
    }

    /// The files `names`, made now, each with the sound of the fixture.
    fn files(&self, names: &[&str]) -> Vec<PathBuf> {
        names
            .iter()
            .map(|name| {
                let path = self.dir.path().join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(&path, SONG).unwrap();
                path
            })
            .collect()
    }
}

fn counts(view: &View) -> Vec<(Kind, usize)> {
    view.groups
        .iter()
        .map(|group| (group.kind, group.count))
        .collect()
}

fn with_mpv(body: impl FnOnce(Arc<MpvLib>) + Send + 'static) {
    libmpv::run_mpv(120, |dll| body(MpvLib::load(&dll).unwrap()));
}

/// Names in `dir` that did not come from [`Bench::files`].
fn made_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| !name.ends_with(".m4a"))
        .collect();
    names.sort();
    names
}

#[test]
fn the_same_file_is_listed_once() {
    let mut bench = Bench::ready(None);
    let files = bench.files(&["song.m4a"]);
    assert_eq!(bench.session.add(&files), Added { new: 1, refused: 0 });
    assert_eq!(bench.session.add(&files), Added { new: 0, refused: 0 });
    let other = bench.dir.path().join(".").join("song.m4a");
    assert_eq!(bench.session.add(&[other]), Added { new: 0, refused: 0 });
    if cfg!(windows) {
        let shouted = bench.dir.path().join("SONG.M4A");
        assert_eq!(bench.session.add(&[shouted]), Added { new: 0, refused: 0 });
    }
    let folder = bench.dir.path().to_path_buf();
    bench.files(&["second.m4a"]);
    bench.session.add_folder(&folder);
    let view = bench.until(|view| view.can_start);
    assert_eq!(counts(&view), [(Kind::Audio, 2)]);
}

#[test]
fn addresses_models_and_subtitles_are_refused() {
    let mut bench = Bench::ready(None);
    let added = bench.session.add(&[
        PathBuf::from("https://example.test/a.mp3"),
        PathBuf::from("model.glb"),
        PathBuf::from("film.srt"),
        PathBuf::from("notes"),
        PathBuf::from(r"\\127.0.0.1\share\a.mp3"),
    ]);
    assert_eq!(added, Added { new: 1, refused: 4 });
}

#[test]
fn a_folder_leaves_out_the_preview_beside_its_recording() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "VID_20990101_000000_00_001.insv",
        "VID_20990101_000000_10_001.insv",
        "LRV_20990101_000000_11_001.insv",
        "LRV_20990101_000000_11_002.lrv",
    ] {
        std::fs::write(dir.path().join(name), b"x").unwrap();
    }
    let mut listed: Vec<_> = folder_files(dir.path(), &[])
        .unwrap()
        .into_iter()
        .map(|(path, _)| path.file_name().unwrap().to_owned())
        .collect();
    listed.sort();
    assert_eq!(
        listed,
        [
            "LRV_20990101_000000_11_002.lrv",
            "VID_20990101_000000_00_001.insv"
        ]
    );
}

#[test]
fn a_folder_adds_only_the_kinds_in_the_list() {
    let mut bench = Bench::ready(None);
    let first = bench.files(&["a.m4a"]);
    bench.files(&[
        "folder/b.m4a",
        "folder/c.png",
        "folder/d.mp4",
        "folder/e.srt",
        "folder/.hidden.m4a",
        "folder/inner/f.m4a",
    ]);
    let folder = bench.dir.path().join("folder");
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Hidden, then system.
        for (name, attribute) in [("g.m4a", 0x2), ("h.m4a", 0x4)] {
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .attributes(attribute)
                .open(folder.join(name))
                .unwrap();
        }
    }
    bench.session.add(&first);
    bench.session.add_folder(&folder);
    assert!(
        !bench.session.view().can_start,
        "not while a folder is read"
    );
    assert!(bench.session.view().scanning);
    let view = bench.until(|view| view.can_start);
    assert!(!view.scanning);
    assert_eq!(counts(&view), [(Kind::Audio, 2)]);

    bench.session.clear();
    bench.session.add_folder(&folder);
    let view = bench.until(|view| !view.groups.is_empty());
    assert_eq!(
        counts(&view),
        [(Kind::Audio, 1), (Kind::Picture, 1), (Kind::Video, 1)]
    );
}

#[test]
fn a_cleared_list_takes_nothing_from_a_folder_still_being_read() {
    let mut bench = Bench::ready(None);
    bench.files(&["folder/a.m4a"]);
    bench.session.add_folder(&bench.dir.path().join("folder"));
    bench.session.clear();
    bench
        .session
        .add_folder(&bench.dir.path().join("nothing here"));
    let deadline = Instant::now() + LONGEST;
    while lock(&bench.session.shared.inbox).scans.len() < 2 {
        assert!(Instant::now() < deadline, "a folder is not listed");
        thread::yield_now();
    }
    bench.session.poll();
    assert!(bench.session.view().groups.is_empty());
}

#[test]
fn start_twice_gives_one_batch() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        assert_eq!(bench.session.start(), Start::Empty);
        let files = bench.files(&["one.m4a", "two.m4a"]);
        bench.session.add(&files);
        assert_eq!(bench.start(), Start::Started);
        assert!(bench.session.running());
        assert_eq!(bench.session.start(), Start::AlreadyRunning);
        // Convert ends the reading ahead.
        let inbox = lock(&bench.session.shared.inbox);
        assert!(inbox.looking.is_none() && inbox.unread.is_empty());
        drop(inbox);
        let summary = bench.done();
        assert_eq!(summary.made.len(), 2);
        assert_eq!(made_in(bench.dir.path()), ["one.wav", "two.wav"]);
        assert_eq!(bench.notices, [Notice::Finished { made: 2, failed: 0 }]);
        assert!(!bench.session.running());
        assert!(!bench.session.view().can_start);
        assert_eq!(bench.session.start(), Start::Empty);
        // The files of the list again change nothing.
        assert_eq!(bench.session.add(&files[..1]), Added::default());
        assert!(matches!(bench.session.view().phase, Phase::Done(_)));
        // A new list after the end.
        bench.session.clear();
        bench.session.add(&files[..1]);
        let view = bench.session.view();
        assert_eq!(view.phase, Phase::Choosing);
        assert_eq!(counts(&view), [(Kind::Audio, 1)]);
    });
}

/// The memory free when a batch starts counts, not the one free when the panel opened.
#[test]
fn the_limits_are_those_of_the_start_not_of_the_opening() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        let workers = Arc::new(AtomicUsize::new(1));
        let now = Arc::clone(&workers);
        let tools = Tools {
            ffmpeg: None,
            mpv: bench.session.shared.tools.mpv.clone(),
            cache_dir: bench.cache.path().to_path_buf(),
        };
        let (started, starts) = channel();
        let fake = Fake {
            started: Mutex::new(Some(started)),
            ..Fake::default()
        };
        let limits = Box::new(move || Limits {
            light: now.load(Ordering::SeqCst),
            ..Limits::for_processors(1)
        });
        bench.session = Session::new_asking(Arc::new(fake), limits, tools, Saved::default());
        bench.tools = Last(Arc::clone(&bench.session.shared.tools));
        let (wake, woken) = channel();
        bench.session.set_waker(move || {
            let _ = wake.send(());
        });
        bench.woken = woken;
        workers.store(2, Ordering::SeqCst);
        bench.until(|view| view.ready);
        let files = bench.files(&["a/wait.m4a", "b/wait.m4a"]);
        bench.session.add(&files);
        assert_eq!(bench.start(), Start::Started);
        // The two last until the cancel: both under way, or only one.
        for _ in &files {
            starts.recv_timeout(LONGEST).expect("both at once");
        }
        bench.session.cancel();
        bench.done();
    });
}

#[test]
fn files_cannot_be_added_while_running() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        let files = bench.files(&["wait.m4a", "other/late.m4a"]);
        bench.session.add(&files[..1]);
        assert_eq!(bench.start(), Start::Started);
        assert_eq!(bench.session.add(&files[1..]), Added { new: 0, refused: 0 });
        bench.session.add_folder(&bench.dir.path().join("other"));
        bench.session.clear();
        bench
            .session
            .set_destination(Destination::Folder("x".into()));
        bench.session.set_quality(Kind::Audio, Quality::Small);
        let view = bench.session.view();
        assert!(matches!(view.phase, Phase::Running(_)));
        assert_eq!(counts(&view), [(Kind::Audio, 1)]);
        assert_eq!(view.destination, Destination::Beside);
        assert_eq!(view.groups[0].choice.quality, Quality::High);
        assert!(!view.can_start);
        bench.session.cancel();
        let summary = bench.done();
        assert!(summary.cancelled);
        assert_eq!((summary.made.len(), summary.left), (0, 1));
        assert!(made_in(bench.dir.path()).iter().all(|name| name == "other"));
    });
}

#[test]
fn a_read_only_folder_asks_for_another() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        let files = bench.files(&["free/one.m4a", "locked/two.m4a", "locked/three.m4a"]);
        bench.session.add(&files);
        assert_eq!(bench.start(), Start::Started);
        let summary = bench.done();
        assert_eq!((summary.made.len(), summary.failed.len()), (1, 2));
        assert!(bench.session.view().needs_folder);
        assert_eq!(bench.start(), Start::NeedsFolder);

        let out = bench.dir.path().join("out");
        fs::create_dir(&out).unwrap();
        bench
            .session
            .set_destination(Destination::Folder(out.clone()));
        let view = bench.session.view();
        assert_eq!(view.phase, Phase::Choosing);
        assert!(!view.needs_folder);
        assert_eq!(counts(&view), [(Kind::Audio, 2)]);
        assert_eq!(bench.session.saved().folder, Some(out.clone()));

        // Beside is still no good for these.
        bench.session.set_destination(Destination::Beside);
        assert_eq!(bench.start(), Start::NeedsFolder);
        bench
            .session
            .set_destination(Destination::Folder(out.clone()));
        assert_eq!(bench.start(), Start::Started);
        let summary = bench.done();
        assert_eq!((summary.made.len(), summary.failed.len()), (2, 0));
        assert!(!bench.session.view().needs_folder);
        assert_eq!(made_in(&out), ["three.wav", "two.wav"]);
        assert_eq!(made_in(&bench.dir.path().join("free")), ["one.wav"]);
    });
}

/// Starts and waits for the end.
fn run(bench: &mut Bench) -> Summary {
    assert_eq!(bench.start(), Start::Started);
    bench.done()
}

/// A new folder `name`, chosen as the destination.
fn choose_folder(bench: &mut Bench, name: &str) -> PathBuf {
    let folder = bench.dir.path().join(name);
    fs::create_dir_all(&folder).unwrap();
    bench
        .session
        .set_destination(Destination::Folder(folder.clone()));
    folder
}

#[test]
fn a_chosen_folder_gone_before_the_start_is_asked_for() {
    with_mpv(|lib| {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        // As the settings of an earlier run may say.
        let saved = Saved {
            folder: Some(gone),
            ..Saved::default()
        };
        let mut bench = Bench::new(Fake::default(), saved, Some(lib));
        bench.until(|view| view.ready);
        bench.session.add(&bench.files(&["one.m4a"]));
        assert!(!bench.session.view().needs_folder);
        for _ in 0..2 {
            assert_eq!(bench.start(), Start::NeedsFolder);
            let view = bench.session.view();
            assert!(view.needs_folder);
            assert_eq!(view.phase, Phase::Choosing);
        }
        // A file is no folder.
        let file = bench.files(&["file.txt"]).remove(0);
        bench.session.set_destination(Destination::Folder(file));
        assert!(!bench.session.view().needs_folder);
        assert_eq!(bench.start(), Start::NeedsFolder);
        let out = choose_folder(&mut bench, "out");
        assert_eq!(run(&mut bench).made.len(), 1);
        assert_eq!(made_in(&out), ["one.wav"]);
    });
}

#[test]
fn a_chosen_folder_gone_during_the_batch_keeps_the_files() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        bench.session.add(&bench.files(&["unplug.m4a", "two.m4a"]));
        choose_folder(&mut bench, "disk");
        let summary = run(&mut bench);
        assert_eq!((summary.made.len(), summary.failed.len()), (0, 2));
        assert!(bench.session.view().needs_folder);
        assert_eq!(bench.start(), Start::NeedsFolder);
        // Beside is another destination too.
        bench.session.set_destination(Destination::Beside);
        let view = bench.session.view();
        assert_eq!(view.phase, Phase::Choosing);
        assert_eq!(counts(&view), [(Kind::Audio, 2)]);
    });
}

#[test]
fn a_chosen_folder_that_takes_no_file_keeps_the_files() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        bench.session.add(&bench.files(&["one.m4a", "two.m4a"]));
        // The same bad folder a second time, then a good one.
        for _ in 0..2 {
            let locked = choose_folder(&mut bench, "locked");
            assert_eq!(bench.session.view().phase, Phase::Choosing);
            let summary = run(&mut bench);
            assert_eq!((summary.made.len(), summary.failed.len()), (0, 2));
            assert!(bench.session.view().needs_folder);
            assert_eq!(bench.start(), Start::NeedsFolder);
            assert!(made_in(&locked).is_empty());
        }
        let out = choose_folder(&mut bench, "out");
        assert_eq!(counts(&bench.session.view()), [(Kind::Audio, 2)]);
        assert_eq!(run(&mut bench).made.len(), 2);
        assert!(!bench.session.view().needs_folder);
        assert_eq!(made_in(&out), ["one.wav", "two.wav"]);
    });
}

/// Where the system says it before the start.
#[cfg(unix)]
#[test]
fn a_chosen_folder_without_write_permission_is_known_before_the_start() {
    use std::os::unix::fs::PermissionsExt;
    let mut bench = Bench::ready(None);
    bench.session.add(&bench.files(&["one.m4a"]));
    let closed = choose_folder(&mut bench, "closed");
    let set = |mode| fs::set_permissions(&closed, fs::Permissions::from_mode(mode)).unwrap();
    set(0o500);
    let start = bench.start();
    let writable = crate::common::util::is_writable(&closed);
    set(0o700);
    // Root may write anywhere.
    if !writable {
        assert_eq!(start, Start::NeedsFolder);
        assert!(bench.session.view().needs_folder);
    }
}

#[test]
fn a_cancelled_or_stopped_batch_offers_no_retry() {
    with_mpv(|lib| {
        for last in ["wait.m4a", "full.m4a"] {
            let (started, writing) = channel();
            let fake = Fake {
                started: Mutex::new(Some(started)),
                ..Fake::default()
            };
            let mut bench = Bench::new(fake, Saved::default(), Some(Arc::clone(&lib)));
            bench.until(|view| view.ready);
            let last = format!("free/{last}");
            let files = bench.files(&["locked/one.m4a", &last, "free/never.m4a"]);
            bench.session.add(&files);
            assert_eq!(bench.start(), Start::Started);
            if last.ends_with("wait.m4a") {
                while !writing.recv_timeout(LONGEST).unwrap().ends_with("wait.m4a") {}
                bench.session.cancel();
            }
            let summary = bench.done();
            assert_eq!(summary.failed[0].1, Failure::CannotWrite);
            assert!(summary.left > 0, "{summary:?}");
            assert!(!bench.session.view().needs_folder);
            choose_folder(&mut bench, "out");
            let view = bench.session.view();
            assert!(matches!(view.phase, Phase::Done(_)));
            assert_eq!(counts(&view), [(Kind::Audio, 3)]);
        }
    });
}

#[test]
fn what_was_read_is_not_read_again() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        let files = bench.files(&["locked/one.m4a", "locked/plain.m4a"]);
        // A WAV source is skipped, so nothing of it is lost.
        let plain = bench.dir.path().join("locked/skipped.wav");
        fs::write(&plain, wav()).unwrap();
        bench.session.add(&files);
        bench.session.add(&[plain]);
        let deadline = Instant::now() + LONGEST;
        while bench.session.files.iter().any(|file| file.read.is_none()) {
            assert!(Instant::now() < deadline, "not all files are read");
            thread::yield_now();
            bench.session.poll();
            // Results that lose nothing wake nobody.
            bench.session.set_quality(Kind::Audio, Quality::High);
        }
        run(&mut bench);
        choose_folder(&mut bench, "out");
        let inbox = lock(&bench.session.shared.inbox);
        assert!(inbox.unread.is_empty() && inbox.looking.is_none());
        drop(inbox);
        assert_eq!(
            bench.session.view().warnings,
            [Warning {
                loss: Loss::Chapters,
                files: 2
            }]
        );
    });
}

/// What the reader finds in the fixture.
fn song_facts(lib: &Arc<MpvLib>) -> MediaFacts {
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("song.m4a");
    fs::write(&song, SONG).unwrap();
    Reader::new(lib)
        .unwrap()
        .media(&song, &AtomicBool::new(false))
        .unwrap()
}

/// The header of the only file of the list, as the thread that reads it leaves it.
fn read_arrives(bench: &Bench, facts: &MediaFacts) {
    let id = bench.session.files[0].id;
    lock(&bench.session.shared.inbox)
        .read
        .push((id, Some(Facts::Media(Box::new(facts.clone())))));
}

const ONE_LOSS: [Warning; 1] = [Warning {
    loss: Loss::Chapters,
    files: 1,
}];

#[test]
fn a_header_read_twice_is_counted_once() {
    with_mpv(|lib| {
        let facts = song_facts(&lib);
        // Without libmpv, so that nothing reads by itself.
        let mut bench = Bench::ready(None);
        bench.session.add(&bench.files(&["song.m4a"]));
        for _ in 0..2 {
            read_arrives(&bench, &facts);
            bench.session.poll();
            assert_eq!(bench.session.view().warnings, ONE_LOSS);
        }
    });
}

#[test]
fn a_header_read_before_the_capabilities_arrived_is_counted() {
    with_mpv(|lib| {
        let facts = song_facts(&lib);
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let fake = Fake {
            gate: Some(Arc::clone(&gate)),
            ..Fake::default()
        };
        let mut bench = Bench::new(fake, Saved::default(), None);
        bench.session.add(&bench.files(&["song.m4a"]));
        read_arrives(&bench, &facts);
        bench.session.poll();
        assert!(bench.session.view().warnings.is_empty());
        *lock(&gate.0) = true;
        gate.1.notify_all();
        let view = bench.until(|view| view.ready);
        assert_eq!(view.warnings, ONE_LOSS);
    });
}

#[test]
fn ten_thousand_warnings_follow_a_choice_quickly() {
    with_mpv(|lib| {
        let dir = tempfile::tempdir().unwrap();
        let song = dir.path().join("song.m4a");
        fs::write(&song, SONG).unwrap();
        let facts = Reader::new(&lib)
            .unwrap()
            .media(&song, &AtomicBool::new(false))
            .unwrap();
        // Without libmpv, so that nothing reads the made-up paths.
        let mut bench = Bench::ready(None);
        let files: Vec<PathBuf> = (0..10_000)
            .map(|n| bench.dir.path().join(format!("{n}.mp3")))
            .collect();
        bench.session.add(&files);
        let ids: Vec<u64> = bench.session.files.iter().map(|file| file.id).collect();
        lock(&bench.session.shared.inbox)
            .read
            .extend(ids.into_iter().map(|id| {
                let facts = Facts::Media(Box::new(facts.clone()));
                (id, Some(facts))
            }));
        bench.session.poll();
        let all = [Warning {
            loss: Loss::Chapters,
            files: 10_000,
        }];
        assert_eq!(bench.session.view().warnings, all);
        let timed = |name: &str, body: &mut dyn FnMut()| {
            let started = Instant::now();
            body();
            let took = started.elapsed();
            eprintln!("{name}: {took:?}");
            assert!(took < Duration::from_millis(200), "{name}: {took:?}");
        };
        timed("choose", &mut || {
            bench.session.choose(Kind::Audio, Format::Wav)
        });
        timed("set_quality", &mut || {
            bench.session.set_quality(Kind::Audio, Quality::Small)
        });
        timed("view", &mut || {
            assert_eq!(bench.session.view().warnings, all);
        });
    });
}

#[test]
fn adding_nothing_keeps_the_end_and_the_files_that_wait() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        bench.session.add(&bench.files(&["locked/one.m4a"]));
        run(&mut bench);
        assert_eq!(bench.session.add(&[]), Added::default());
        let refused = [
            PathBuf::from("notes"),
            PathBuf::from("https://a.test/a.mp3"),
        ];
        assert_eq!(bench.session.add(&refused), Added { new: 0, refused: 2 });
        let view = bench.session.view();
        assert!(matches!(view.phase, Phase::Done(_)) && view.needs_folder);
        choose_folder(&mut bench, "out");
        assert_eq!(counts(&bench.session.view()), [(Kind::Audio, 1)]);
    });
}

#[test]
fn a_thread_that_does_not_start_leaves_nothing_stuck() {
    with_mpv(|lib| {
        NO_THREADS.set(true);
        let mut bench = Bench::new(Fake::default(), Saved::default(), Some(lib));
        // No thread asks what can be written: nothing is offered.
        assert!(bench.session.view().ready);
        bench.session.add_folder(bench.dir.path());
        assert_eq!(bench.session.scanning, 0);
        NO_THREADS.set(false);

        let mut bench = Bench::ready(bench.session.shared.tools.mpv.clone());
        NO_THREADS.set(true);
        bench.session.add(&bench.files(&["one.m4a"]));
        assert!(lock(&bench.session.shared.inbox).looking.is_none());
        NO_THREADS.set(false);
        assert!(bench.session.view().can_start);
    });
}

/// A WAV file of a moment of silence.
fn wav() -> Vec<u8> {
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + 960_u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    for field in [16, 0x0001_0001, 48_000, 96_000, 0x0010_0002_u32] {
        wav.extend(field.to_le_bytes());
    }
    wav.extend(b"data");
    wav.extend(960_u32.to_le_bytes());
    wav.resize(wav.len() + 960, 0);
    wav
}

/// Where the system says it before the start.
#[cfg(unix)]
#[test]
fn a_folder_without_write_permission_is_known_before_the_start() {
    use std::os::unix::fs::PermissionsExt;
    let mut bench = Bench::ready(None);
    let files = bench.files(&["closed/one.m4a"]);
    let closed = bench.dir.path().join("closed");
    let set = |mode| fs::set_permissions(&closed, fs::Permissions::from_mode(mode)).unwrap();
    bench.session.add(&files);
    set(0o500);
    let start = bench.start();
    let writable = crate::common::util::is_writable(&closed);
    set(0o700);
    // Root may write anywhere.
    if !writable {
        assert_eq!(start, Start::NeedsFolder);
    }
}

#[test]
fn ten_thousand_files_are_added_in_under_200_ms() {
    let mut bench = Bench::ready(None);
    let files: Vec<PathBuf> = (0..10_000)
        .map(|n| bench.dir.path().join(format!("{n}.mp3")))
        .collect();
    let started = Instant::now();
    assert_eq!(bench.session.add(&files).new, 10_000);
    let view = bench.session.view();
    let took = started.elapsed();
    assert_eq!(counts(&view), [(Kind::Audio, 10_000)]);
    assert!(took < Duration::from_millis(200), "{took:?}");
}

#[test]
fn a_format_gone_from_the_build_falls_back() {
    let mut saved = Saved::default();
    saved.choices.audio = Choice {
        format: Format::Flac,
        quality: Quality::Medium,
        size: Default::default(),
    };
    let mut bench = Bench::new(Fake::default(), saved.clone(), None);
    bench.until(|view| view.ready);
    bench.session.add(&bench.files(&["a.m4a", "b.png"]));
    let view = bench.session.view();
    assert_eq!(view.groups[0].formats, [Format::Wav]);
    assert_eq!(
        view.groups[0].choice,
        Choice {
            format: Format::Wav,
            quality: Quality::Medium,
            size: Default::default(),
        }
    );
    assert_eq!(view.groups[1].formats, Format::all_for(Kind::Picture));
    assert!(bench.settle().can_start);
    bench.session.choose(Kind::Audio, Format::Mp3);
    assert_eq!(bench.session.saved(), saved, "what was saved is kept");
    bench.session.choose(Kind::Audio, Format::Wav);
    assert_eq!(bench.session.saved().choices.audio.format, Format::Wav);
}

#[test]
fn nothing_starts_before_it_is_known_what_can_be_written() {
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let fake = Fake {
        gate: Some(Arc::clone(&gate)),
        ..Fake::default()
    };
    let mut bench = Bench::new(fake, Saved::default(), None);
    bench.session.add(&bench.files(&["a.m4a"]));
    let view = bench.session.view();
    assert!(!view.ready && !view.can_start);
    assert!(view.groups[0].formats.is_empty());
    assert_eq!(bench.session.start(), Start::Empty);
    *lock(&gate.0) = true;
    gate.1.notify_all();
    let view = bench.until(|view| view.ready && !view.scanning);
    assert_eq!(view.groups[0].formats, [Format::Wav]);
    assert!(view.can_start);
}

#[test]
fn what_will_be_lost_is_said_before_the_start() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        bench.session.add(&bench.files(&["a.m4a", "b.m4a"]));
        let view = bench.until(|view| view.warnings.iter().any(|w| w.files == 2));
        assert_eq!(
            view.warnings,
            [Warning {
                loss: Loss::Chapters,
                files: 2
            }]
        );
        bench.session.clear();
        assert!(bench.session.view().warnings.is_empty());
    });
}

#[test]
fn dropping_the_session_removes_what_was_being_written() {
    with_mpv(|lib| {
        let (started, writing) = channel();
        let fake = Fake {
            started: Mutex::new(Some(started)),
            ..Fake::default()
        };
        let mut bench = Bench::new(fake, Saved::default(), Some(lib));
        bench.until(|view| view.ready);
        bench.session.add(&bench.files(&["wait.m4a"]));
        assert_eq!(bench.start(), Start::Started);
        writing.recv_timeout(LONGEST).unwrap();
        let Bench {
            dir,
            cache: _cache,
            tools: _tools,
            session,
            ..
        } = bench;
        drop(session);
        assert!(made_in(dir.path()).is_empty());
    });
}

#[test]
fn dropped_folders_are_listed_and_dropped_files_added() {
    let mut bench = Bench::ready(None);
    let first = bench.files(&["a.m4a"]);
    bench.files(&["folder/b.m4a", "folder/c.png"]);
    let folder = bench.dir.path().join("folder");
    let notes = bench.dir.path().join("notes.txt");
    fs::write(&notes, b"text").unwrap();
    // The folder stands first: it is listed after the files, so that their kinds decide.
    let added = bench.session.drop_paths(&[folder, first[0].clone(), notes]);
    assert_eq!(added, Added { new: 1, refused: 0 });
    let view = bench.until(|view| !view.scanning);
    assert_eq!(counts(&view), [(Kind::Audio, 2)]);
}

#[test]
fn an_opened_panel_starts_with_the_open_file() {
    let mut bench = Bench::ready(None);
    let files = bench.files(&["open.m4a", "other.m4a", "added.m4a"]);
    let listed = |bench: &Bench| {
        bench
            .session
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect::<Vec<_>>()
    };
    bench.session.panel_opened(Some(&files[0]));
    assert_eq!(listed(&bench), files[..1]);
    // A list the user did not touch follows the open file, and empties with none.
    bench.session.panel_closed();
    bench.session.panel_opened(Some(&files[1]));
    assert_eq!(listed(&bench), files[1..2]);
    bench.session.panel_closed();
    bench.session.panel_opened(None);
    assert!(listed(&bench).is_empty());
    // One the user added to is kept.
    bench.session.panel_opened(Some(&files[0]));
    bench.session.add(&files[2..]);
    bench.session.panel_closed();
    bench.session.panel_opened(Some(&files[1]));
    assert_eq!(listed(&bench), [files[0].clone(), files[2].clone()]);
}

#[test]
fn the_end_of_a_batch_is_shown_until_it_has_been_seen() {
    let mut bench = Bench::ready(None);
    let files = bench.files(&["one.m4a", "two.m4a"]);
    bench.session.panel_opened(Some(&files[0]));
    assert_eq!(bench.start(), Start::Started);
    bench.session.panel_closed();
    bench.done();
    // It ended with the panel closed.
    bench.session.panel_opened(Some(&files[1]));
    assert!(matches!(bench.session.view().phase, Phase::Done(_)));
    bench.session.panel_closed();
    bench.session.panel_opened(Some(&files[1]));
    let view = bench.session.view();
    assert_eq!(view.phase, Phase::Choosing);
    assert_eq!(counts(&view), [(Kind::Audio, 1)]);
}

/// What kinds the groups hold, when the list holds a video and `folder` is added or dropped.
fn with_a_video(names: &[&str], dropped: bool) -> Vec<(Kind, usize)> {
    let mut bench = Bench::ready(None);
    let video = bench.files(&["film.mp4"]);
    bench.files(names);
    let folder = bench.dir.path().join("folder");
    bench.session.add(&video);
    if dropped {
        bench.session.drop_paths(&[folder]);
    } else {
        bench.session.add_folder(&folder);
    }
    counts(&bench.until(|view| !view.scanning))
}

#[test]
fn a_folder_with_none_of_the_listed_kinds_adds_every_kind() {
    for dropped in [false, true] {
        let songs = ["folder/a.m4a", "folder/b.m4a", "folder/c.png"];
        assert_eq!(
            with_a_video(&songs, dropped),
            [(Kind::Audio, 2), (Kind::Picture, 1), (Kind::Video, 1)]
        );
        let mixed = ["folder/a.m4a", "folder/b.mp4"];
        assert_eq!(with_a_video(&mixed, dropped), [(Kind::Video, 2)]);
    }
}

#[test]
fn convert_waits_for_the_destination_to_be_checked() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        bench.session.add(&bench.files(&["one.m4a"]));
        bench.settle();
        assert_eq!(bench.session.start(), Start::Checking);
        // Nothing is known until the session takes the answer in.
        let view = bench.session.view();
        assert_eq!(view.phase, Phase::Choosing);
        assert!(view.scanning && !view.can_start);
        assert!(!bench.session.running());
        assert_eq!(bench.session.start(), Start::Checking);
        // Then it starts by itself, once.
        bench.done();
        assert_eq!(bench.notices, [Notice::Finished { made: 1, failed: 0 }]);
        assert_eq!(made_in(bench.dir.path()), ["one.wav"]);
    });
}

#[test]
fn what_changes_during_the_check_gives_it_up() {
    with_mpv(|lib| {
        type Change = fn(&mut Bench);
        let changes: [Change; 4] = [
            |bench| bench.session.cancel(),
            |bench| bench.session.clear(),
            |bench| bench.session.set_destination(Destination::Beside),
            |bench| {
                let more = bench.files(&["two.m4a"]);
                bench.session.add(&more);
            },
        ];
        for change in changes {
            let mut bench = Bench::ready(Some(Arc::clone(&lib)));
            bench.session.add(&bench.files(&["one.m4a"]));
            bench.settle();
            assert_eq!(bench.session.start(), Start::Checking);
            let answers = bench.answers();
            arrive(&answers, 1);
            change(&mut bench);
            let view = bench.settle();
            assert_eq!(view.phase, Phase::Choosing);
            assert!(!view.scanning && !view.needs_folder);
        }
    });
}

#[test]
fn dropped_paths_are_sorted_out_away_from_the_caller() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        bench.session.add(&bench.files(&["done.m4a"]));
        run(&mut bench);
        let notes = bench.files(&["notes.txt"]);
        assert_eq!(bench.session.drop_paths(&notes), Added::default());
        let view = bench.until(|view| !view.scanning);
        assert!(
            matches!(view.phase, Phase::Done(_)),
            "no folder, no new list"
        );
        bench.files(&["folder/a.m4a"]);
        bench.session.drop_paths(&[bench.dir.path().join("folder")]);
        assert!(matches!(bench.session.view().phase, Phase::Done(_)));
        let view = bench.until(|view| !view.scanning);
        assert_eq!(view.phase, Phase::Choosing);
        assert_eq!(counts(&view), [(Kind::Audio, 1)]);
    });
}

/// A second name for the folder `real`.
fn link(real: &Path, name: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(real, name).unwrap();
    #[cfg(windows)]
    {
        // A junction, which needs no right that a symbolic link does.
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([name, real])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

#[test]
fn a_file_reached_by_two_folders_is_listed_once_when_they_are_resolved() {
    let mut bench = Bench::ready(None);
    let files = bench.files(&["real/song.m4a"]);
    let name = bench.dir.path().join("linked");
    link(&bench.dir.path().join("real"), &name);
    bench.session.add(&files);
    bench.session.add(&[name.join("song.m4a")]);
    bench.until(|view| counts(view) == [(Kind::Audio, 1)]);
    assert!(bench.settle().can_start);
}

#[test]
fn an_opened_panel_keeps_a_running_batch() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        let files = bench.files(&["wait.m4a", "other.m4a"]);
        bench.session.panel_opened(Some(&files[0]));
        bench.settle();
        assert_eq!(bench.session.start(), Start::Checking);
        // Still being checked, then running.
        for _ in 0..2 {
            bench.session.panel_closed();
            bench.session.panel_opened(Some(&files[1]));
            assert_eq!(bench.session.files[0].path, files[0]);
            bench.until(|view| matches!(view.phase, Phase::Running(_)));
        }
    });
}

#[test]
fn an_opened_panel_keeps_the_files_that_wait_for_a_folder() {
    with_mpv(|lib| {
        let other = |bench: &Bench| bench.files(&["other.m4a"]).remove(0);
        // Known before the start.
        let saved = Saved {
            folder: Some(PathBuf::from("gone")),
            ..Saved::default()
        };
        let mut bench = Bench::new(Fake::default(), saved, Some(Arc::clone(&lib)));
        bench.until(|view| view.ready);
        let files = bench.files(&["one.m4a"]);
        bench.session.panel_opened(Some(&files[0]));
        assert_eq!(bench.start(), Start::NeedsFolder);
        bench.session.panel_closed();
        bench.session.panel_opened(Some(&other(&bench)));
        assert!(bench.session.view().needs_folder);
        assert_eq!(bench.session.files[0].path, files[0]);
        // Found at the end of a batch.
        let mut bench = Bench::ready(Some(lib));
        let files = bench.files(&["locked/one.m4a"]);
        bench.session.panel_opened(Some(&files[0]));
        run(&mut bench);
        for _ in 0..2 {
            bench.session.panel_closed();
            bench.session.panel_opened(Some(&other(&bench)));
            let view = bench.session.view();
            assert!(matches!(view.phase, Phase::Done(_)) && view.needs_folder);
        }
    });
}

#[test]
fn a_drop_with_nothing_to_take_is_known_by_the_names() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        let takes = |bench: &Bench, names: &[&str]| {
            let paths: Vec<PathBuf> = names.iter().map(PathBuf::from).collect();
            bench.session.takes(&paths)
        };
        assert!(takes(&bench, &["a.m4a"]));
        assert!(takes(&bench, &["model.glb", "a.mp4"]));
        // What may be a folder can only be told on the disk.
        assert!(takes(&bench, &["music"]));
        assert!(takes(&bench, &["Vol.2"]));
        assert!(!takes(
            &bench,
            &["model.glb", "film.SRT", "https://a.test/a.mp3"]
        ));
        assert!(!takes(&bench, &[]));
        bench.session.add(&bench.files(&["wait.m4a"]));
        assert_eq!(bench.start(), Start::Started);
        assert!(!takes(&bench, &["a.m4a"]));
    });
}

/// A session whose folders named `r-…` and `c-…` do not answer until opened.
fn held(mpv: Option<Arc<MpvLib>>) -> (Bench, Arc<Held>) {
    let fake = Fake::default();
    let held = Arc::clone(&fake.held);
    let mut bench = Bench::new(fake, Saved::default(), mpv);
    bench.until(|view| view.ready);
    (bench, held)
}

#[test]
fn an_answer_to_a_check_given_up_does_not_hide_the_next() {
    with_mpv(|lib| {
        for order in [["c-new", "c-old"], ["c-old", "c-new"]] {
            let (mut bench, held) = held(Some(Arc::clone(&lib)));
            let files = bench.files(&["c-old/one.m4a", "c-new/two.m4a"]);
            bench.session.add(&files[..1]);
            bench.settle();
            assert_eq!(bench.session.start(), Start::Checking);
            let old = bench.answers();
            held.asked(1);
            bench.session.clear();
            bench.session.add(&files[1..]);
            bench.settle();
            assert_eq!(bench.session.start(), Start::Checking);
            let new = bench.answers();
            for name in order {
                held.open(name);
                arrive(if name == "c-old" { &old } else { &new }, 1);
            }
            assert_eq!(bench.done().made.len(), 1);
        }
    });
}

#[test]
fn nothing_starts_while_the_folders_are_resolved() {
    let (mut bench, held) = held(None);
    let files = bench.files(&["r-real/song.m4a"]);
    let name = bench.dir.path().join("r-linked");
    link(&bench.dir.path().join("r-real"), &name);
    bench.session.add(&files);
    bench.session.add(&[name.join("song.m4a")]);
    let view = bench.session.view();
    assert!(view.scanning && !view.can_start);
    assert_eq!(bench.session.start(), Start::Empty);
    held.open("r-real");
    held.open("r-linked");
    let view = bench.settle();
    assert_eq!(counts(&view), [(Kind::Audio, 1)]);
    assert!(view.can_start);
}

#[test]
fn a_folder_that_takes_too_long_to_resolve_is_not_waited_for() {
    let (mut bench, _held) = held(None);
    bench.session.patience = Duration::from_millis(50);
    bench.session.add(&bench.files(&["r-dead/song.m4a"]));
    assert!(!bench.session.view().can_start);
    while bench.woken.try_recv().is_ok() {}
    // The application is woken to draw Convert again.
    bench.woken.recv_timeout(LONGEST).unwrap();
    bench.session.poll();
    assert!(bench.session.view().can_start);
}

#[test]
fn a_destination_refused_is_said() {
    let mut bench = Bench::ready(None);
    bench.session.add(&bench.files(&["one.m4a"]));
    let gone = bench.dir.path().join("gone");
    bench.session.set_destination(Destination::Folder(gone));
    assert_eq!(bench.start(), Start::NeedsFolder);
    assert_eq!(bench.notices, [Notice::CannotWrite]);
}

#[test]
fn a_session_is_busy_while_a_start_is_checked_or_runs() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        bench.session.add(&bench.files(&["wait.m4a"]));
        bench.settle();
        assert!(!bench.session.busy());
        assert_eq!(bench.session.start(), Start::Checking);
        assert!(bench.session.busy() && !bench.session.running());
        bench.until(|view| matches!(view.phase, Phase::Running(_)));
        assert!(bench.session.busy());
        bench.session.cancel();
        bench.done();
        assert!(!bench.session.busy());
    });
}

#[test]
fn a_drop_that_adds_nothing_changes_nothing() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        let files = bench.files(&["open.m4a", "other.m4a", "notes.txt"]);
        fs::create_dir(bench.dir.path().join("empty")).unwrap();
        let nothing = [files[2].clone(), bench.dir.path().join("empty")];
        bench.session.panel_opened(Some(&files[0]));
        bench.settle();
        let named = [PathBuf::from("film.srt"), PathBuf::from("model.glb")];
        assert_eq!(
            bench.session.drop_paths(&named),
            Added { new: 0, refused: 2 }
        );
        assert!(!bench.session.view().scanning);
        bench.session.drop_paths(&nothing);
        bench.settle();
        // Still the list the panel made: it follows the open file.
        bench.session.panel_opened(Some(&files[1]));
        assert_eq!(bench.session.files[0].path, files[1]);
        bench.settle();
        assert_eq!(bench.session.start(), Start::Checking);
        bench.session.drop_paths(&nothing);
        assert_eq!(bench.done().made.len(), 1);
    });
}

fn arrive(answers: &reading::Asking<bool>, count: usize) {
    let deadline = Instant::now() + LONGEST;
    while answers.waiting_to_be_taken() < count {
        assert!(Instant::now() < deadline, "no answer arrives");
        thread::yield_now();
    }
}

/// A folder that never answers beside a good one, then the good one alone.
fn dead_beside_good(bench: &mut Bench, dead: PathBuf, good: PathBuf) {
    bench.session.add(&[dead, good.clone()]);
    bench.settle();
    bench.session.check_limit = Duration::from_millis(100);
    assert_eq!(bench.start(), Start::NeedsFolder);
    assert_eq!(bench.notices, [Notice::CannotWrite]);
    bench.session.clear();
    bench.session.add(&[good]);
    bench.settle();
    // Far longer than the test waits: only an answer can start it.
    bench.session.check_limit = Duration::from_secs(600);
    assert_eq!(bench.start(), Start::Started);
}

#[test]
fn a_dead_folder_is_refused_at_the_limit_and_holds_no_other() {
    with_mpv(|lib| {
        let (mut bench, _held) = held(Some(lib));
        let files = bench.files(&["c-dead/one.m4a", "good/two.m4a"]);
        dead_beside_good(&mut bench, files[0].clone(), files[1].clone());
    });
}

#[test]
fn a_dead_folder_holds_no_other_under_the_same_root() {
    let (mut bench, _held) = held(None);
    let (dead, good) = ("/c-dead/one.m4a", "/good/two.m4a");
    dead_beside_good(&mut bench, dead.into(), good.into());
}

#[test]
fn a_thousand_folders_are_asked_by_a_few_threads() {
    let (mut bench, held) = held(None);
    let files: Vec<PathBuf> = (0..1000)
        .map(|n| bench.dir.path().join(format!("{n}/song.m4a")))
        .collect();
    bench.session.add(&files);
    bench.settle();
    let resolving = std::mem::take(&mut *lock(&held.threads));
    assert!((1..=16).contains(&resolving.len()), "{}", resolving.len());
    assert_eq!(bench.start(), Start::Started);
    bench.session.cancel();
    let checking = lock(&held.threads).len();
    assert!((1..=16).contains(&checking), "{checking}");
}

#[test]
fn a_folder_not_resolved_in_time_is_asked_about_again() {
    let (mut bench, held) = held(None);
    bench.session.patience = Duration::ZERO;
    let files = bench.files(&["r-dead/one.m4a", "r-dead/two.m4a"]);
    for (asked, file) in (1..).zip(&files) {
        bench.session.add(std::slice::from_ref(file));
        held.asked(asked);
        bench.session.poll();
        assert!(bench.session.resolving.is_empty());
    }
}

#[test]
fn files_already_listed_change_nothing() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        let files = bench.files(&["folder/open.m4a", "other.m4a"]);
        let folder = bench.dir.path().join("folder");
        let listed = |bench: &mut Bench| {
            assert_eq!(bench.session.add(&files[..1]), Added::default());
            bench
                .session
                .drop_paths(&[folder.clone(), files[0].clone()]);
        };
        bench.session.panel_opened(Some(&files[0]));
        bench.settle();
        // Still the list the panel made.
        listed(&mut bench);
        bench.settle();
        bench.session.panel_opened(Some(&files[1]));
        assert_eq!(bench.session.files[0].path, files[1]);
        bench.session.panel_opened(Some(&files[0]));
        bench.settle();
        // A check under way goes on, and the end of the batch stays.
        assert_eq!(bench.session.start(), Start::Checking);
        listed(&mut bench);
        bench.done();
        // The folder now holds what was made too.
        assert_eq!(bench.session.add(&files[..1]), Added::default());
        bench.session.drop_paths(&files[..1]);
        assert!(matches!(bench.settle().phase, Phase::Done(_)));
    });
}

#[test]
fn a_listed_file_added_again_stays_once() {
    let (mut bench, held) = held(None);
    let files = bench.files(&["r-disk/one.m4a", "r-disk/two.m4a"]);
    held.open("r-disk");
    bench.session.add(&files[..1]);
    bench.settle();
    // Listed by its resolved name; now the disk does not answer.
    held.close("r-disk");
    bench.session.patience = Duration::ZERO;
    assert_eq!(bench.session.add(&files).new, 1);
    assert_eq!(bench.session.files.len(), 2);
}

#[test]
fn a_folder_listed_over_files_not_resolved_adds_them_once() {
    let (mut bench, _held) = held(None);
    let files = bench.files(&["r-disk/one.m4a", "r-disk/two.m4a"]);
    bench.session.patience = Duration::ZERO;
    bench.session.add(&files[..1]);
    bench.session.drop_paths(&[bench.dir.path().join("r-disk")]);
    bench.settle();
    assert_eq!(bench.session.files.len(), 2);
}

/// Opens the folders `prefix`0…5 one after the other, over more than a second and a half.
fn open_slowly(held: &Arc<Held>, prefix: &'static str) -> thread::JoinHandle<()> {
    let held = Arc::clone(held);
    thread::spawn(move || {
        for n in 0..6 {
            thread::sleep(Duration::from_millis(250));
            held.open(&format!("{prefix}{n}"));
        }
    })
}

fn six_folders(bench: &Bench, prefix: &str) -> Vec<PathBuf> {
    let names: Vec<String> = (0..6).map(|n| format!("{prefix}{n}/song.m4a")).collect();
    bench.files(&names.iter().map(String::as_str).collect::<Vec<_>>())
}

#[test]
fn slow_folders_that_keep_answering_are_waited_for() {
    with_mpv(|lib| {
        let (mut bench, held) = held(Some(lib));
        let files = six_folders(&bench, "c-");
        bench.session.add(&files);
        bench.settle();
        bench.session.check_limit = Duration::from_secs(1);
        let opening = open_slowly(&held, "c-");
        assert_eq!(bench.start(), Start::Started);
        opening.join().unwrap();
    });
}

#[test]
fn folders_slow_to_resolve_are_waited_for_while_they_answer() {
    let (mut bench, held) = held(None);
    let files = six_folders(&bench, "r-");
    bench.session.patience = Duration::from_secs(1);
    let opening = open_slowly(&held, "r-");
    bench.session.add(&files);
    bench.settle();
    assert_eq!(lock(&held.open).len(), 6);
    opening.join().unwrap();
}

#[test]
fn folders_are_not_resolved_for_longer_than_the_limit_in_all() {
    let (mut bench, _held) = held(None);
    let files = bench.files(&["r-dead/one.m4a"]);
    bench.session.patience = Duration::from_secs(600);
    bench.session.resolve_limit = Duration::from_millis(100);
    bench.session.add(&files);
    bench.settle();
}

#[test]
fn no_more_folders_are_asked_about_after_a_cancel() {
    let (mut bench, held) = held(None);
    let files: Vec<PathBuf> = (0..40)
        .map(|n| bench.dir.path().join(format!("c-{n}/song.m4a")))
        .collect();
    bench.session.add(&files);
    bench.settle();
    assert_eq!(bench.session.start(), Start::Checking);
    let call = bench.answers();
    held.asked(16);
    bench.session.cancel();
    for n in 0..40 {
        held.open(&format!("c-{n}"));
    }
    // Every thread has ended once only the test holds the call.
    let deadline = Instant::now() + LONGEST;
    while Arc::strong_count(&call) > 1 {
        assert!(Instant::now() < deadline, "still asking");
        thread::yield_now();
    }
    assert_eq!(lock(&held.asked).len(), 16);
}

#[test]
fn the_clip_of_a_live_photo_is_not_a_video() {
    const STILL: &[u8] = include_bytes!("../../../tests/fixtures/image/motion-live.jpg");
    const CLIP: &[u8] = include_bytes!("../../../tests/fixtures/image/motion-clip.mov");
    let mut bench = Bench::ready(None);
    let folder = tempfile::tempdir().unwrap();
    let file = |name: &str, bytes: &[u8]| {
        let path = folder.path().join(name);
        fs::write(&path, bytes).unwrap();
        path
    };
    file("IMG_1.jpg", STILL);
    let clip = file("IMG_1.MOV", CLIP);
    // A video with no photo of its name.
    file("IMG_2.mov", CLIP);
    bench.session.add_folder(folder.path());
    bench.settle();
    assert_eq!(
        counts(&bench.session.view()),
        [(Kind::Picture, 1), (Kind::Video, 1)]
    );
    // Added by hand it is converted.
    bench.session.add(std::slice::from_ref(&clip));
    assert_eq!(
        counts(&bench.session.view()),
        [(Kind::Picture, 1), (Kind::Video, 2)]
    );
}

#[test]
fn the_clip_of_a_live_photo_is_a_video_where_its_photo_is_not_listed() {
    const STILL: &[u8] = include_bytes!("../../../tests/fixtures/image/motion-live.jpg");
    const CLIP: &[u8] = include_bytes!("../../../tests/fixtures/image/motion-clip.mov");
    let live = [("IMG_1.JPG", STILL), ("img_1.mov", CLIP)];
    for (others, videos) in [(&[("IMG_2.mov", CLIP)][..], 3), (&[], 2)] {
        let mut bench = Bench::ready(None);
        bench.session.add(&bench.files(&["a.mp4"]));
        let folder = tempfile::tempdir().unwrap();
        for (name, bytes) in live.iter().chain(others) {
            fs::write(folder.path().join(name), bytes).unwrap();
        }
        bench.session.add_folder(folder.path());
        bench.settle();
        assert_eq!(counts(&bench.session.view()), [(Kind::Video, videos)]);
    }
}

#[test]
fn a_live_photo_that_is_not_made_again_still_leaves_its_clip() {
    const STILL: &[u8] = include_bytes!("../../../tests/fixtures/image/motion-live.jpg");
    const CLIP: &[u8] = include_bytes!("../../../tests/fixtures/image/motion-clip.mov");
    let clip = Warning {
        loss: Loss::Clip,
        files: 1,
    };
    let mut bench = Bench::ready(None);
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("IMG_1.JPG"), STILL).unwrap();
    fs::write(folder.path().join("IMG_1.MOV"), CLIP).unwrap();
    bench.session.choose(Kind::Picture, Format::Jpg);
    bench.session.add_folder(folder.path());
    let view = bench.until(|view| !view.warnings.is_empty());
    assert_eq!(counts(&view), [(Kind::Picture, 1)]);
    assert_eq!(bench.session.choices().picture.quality, Quality::High);
    assert_eq!(view.warnings, [clip]);
    bench.session.choose(Kind::Picture, Format::Png);
    let warnings = bench.session.view().warnings;
    assert!(warnings.contains(&clip), "{warnings:?}");
}

#[test]
fn what_a_picture_loses_is_said_without_libmpv() {
    let mut bench = Bench::ready(None);
    let files = bench.files(&["clear.png"]);
    let picture = image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 0]));
    picture.save(&files[0]).unwrap();
    bench.session.add(&files);
    bench.until(|view| !view.warnings.is_empty());
    assert_eq!(
        bench.session.view().warnings,
        [Warning {
            loss: Loss::Transparency,
            files: 1
        }]
    );
    bench.session.choose(Kind::Picture, Format::Png);
    assert_eq!(bench.session.view().warnings, []);
}

#[test]
fn a_folder_of_files_listed_by_path_does_not_give_up_a_check() {
    let (mut bench, held) = held(None);
    bench.files(&["real/song.m4a"]);
    let name = bench.dir.path().join("r-link");
    link(&bench.dir.path().join("real"), &name);
    let out = bench.dir.path().join("c-out");
    fs::create_dir(&out).unwrap();
    bench.session.set_destination(Destination::Folder(out));
    // Listed by the name it was added with: the folder is not resolved in time.
    bench.session.patience = Duration::ZERO;
    bench.session.add(&[name.join("song.m4a")]);
    bench.session.poll();
    assert_eq!(bench.session.start(), Start::Checking);
    bench.session.drop_paths(&[name]);
    let deadline = Instant::now() + LONGEST;
    while bench.session.scanning > 0 {
        assert!(Instant::now() < deadline, "a folder is not listed");
        bench.session.poll();
        thread::yield_now();
    }
    assert!(bench.session.checking.is_some());
    assert_eq!(bench.session.files.len(), 1);
    held.open("c-out");
    held.open("r-link");
}

#[test]
fn a_folder_lent_for_one_file_is_not_one_to_write_beside_it() {
    let mut bench = Bench::ready(None);
    bench.session.add(&bench.files(&["lent/song.m4a"]));
    bench.settle();
    bench
        .session
        .set_lent_folders(|folder| folder.ends_with("lent"));
    // The system says it takes files; the application knows they would not stay.
    assert_eq!(bench.session.start(), Start::NeedsFolder);
    assert!(bench.session.view().needs_folder);
    let out = bench.dir.path().join("out");
    fs::create_dir(&out).unwrap();
    bench.session.set_destination(Destination::Folder(out));
    assert_eq!(bench.session.start(), Start::Checking);
}

#[test]
fn the_batch_is_told_what_the_card_encodes_and_whether_something_plays() {
    let known = Known {
        writer: Arc::new(Fake::default()),
        capabilities: Capabilities::default(),
    };
    let never = AtomicBool::new(false);
    assert_eq!(known.encoders(&never), Ok(CARD));
    for ten_bit in [false, true] {
        let case = ProbeCase {
            encoder: HwEncoder::Amf,
            codec: OutVideo::Hevc,
            ten_bit,
        };
        assert_eq!(known.encodes(case, &never), Ok(ten_bit));
    }
    with_mpv(|lib| {
        let mut bench = Bench::new(Fake::default(), Saved::default(), Some(lib));
        bench.until(|view| view.ready);
        let files = bench.files(&["wait.m4a"]);
        bench.session.add(&files);
        // Said before the start and during the batch.
        bench.session.set_playing(true);
        assert_eq!(bench.start(), Start::Started);
        let playing = |bench: &Bench| match &bench.session.state {
            State::Running(batch) => batch.playing(),
            _ => panic!("not running"),
        };
        assert!(playing(&bench));
        bench.session.set_playing(false);
        assert!(!playing(&bench));
        bench.session.cancel();
        bench.done();
    });
}

#[test]
fn a_chosen_folder_lost_after_some_files_were_made_takes_the_rest_elsewhere() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        bench
            .session
            .add(&bench.files(&["one.m4a", "unplug.m4a", "two.m4a"]));
        choose_folder(&mut bench, "disk");
        let summary = run(&mut bench);
        assert_eq!((summary.made.len(), summary.failed.len()), (1, 2));
        assert!(bench.session.view().needs_folder);
        let out = choose_folder(&mut bench, "out");
        let view = bench.session.view();
        assert_eq!(view.phase, Phase::Choosing);
        assert_eq!(counts(&view), [(Kind::Audio, 2)]);
        // `unplug` would take this one away too.
        assert_eq!(bench.start(), Start::Started);
        bench.done();
        assert!(!out.exists());
    });
}

#[test]
fn an_added_folder_with_nothing_keeps_the_end() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        bench.session.add(&bench.files(&["a.m4a"]));
        let summary = run(&mut bench);
        let empty = bench.dir.path().join("empty");
        fs::create_dir(&empty).unwrap();
        bench.session.add_folder(&empty);
        assert_eq!(bench.settle().phase, Phase::Done(summary));
        bench.files(&["more/b.m4a"]);
        bench.session.add_folder(&bench.dir.path().join("more"));
        let view = bench.settle();
        assert_eq!(view.phase, Phase::Choosing);
        assert_eq!(counts(&view), [(Kind::Audio, 1)]);
    });
}

#[test]
fn what_is_read_only_by_the_batch_is_told_at_its_end() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        // Convert does not wait for the folders, so nothing is polled before the start.
        bench.session.patience = Duration::ZERO;
        bench.session.add(&bench.files(&["a.m4a", "b.m4a"]));
        // No header has been taken in: the panel had nothing to warn of.
        assert!(bench.session.view().warnings.is_empty());
        assert_eq!(bench.session.start(), Start::Checking);
        assert!(bench.session.view().warnings.is_empty());
        let summary = bench.done();
        assert_eq!(summary.lost.len(), 2);
    });
}

/// A bench whose build writes videos, and the card it asks.
fn video_bench(mpv: Option<Arc<MpvLib>>) -> (Bench, Arc<Card>) {
    let fake = Fake {
        videos: true,
        ..Fake::default()
    };
    let card = Arc::clone(&fake.card);
    let mut bench = Bench::new(fake, Saved::default(), mpv);
    bench.until(|view| view.ready);
    (bench, card)
}

/// An H.264 film in MOV, which MP4 and MKV take whole without encoding it.
fn film(bench: &Bench, name: &str) -> PathBuf {
    let path = bench.dir.path().join(name);
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/image");
    fs::copy(fixtures.join("motion-clip.mov"), &path).unwrap();
    path
}

const VIDEOS: [Format; 3] = [Format::Mp4, Format::Mkv, Format::Wav];

#[test]
fn videos_wait_to_know_what_the_computer_encodes() {
    let (mut bench, card) = video_bench(None);
    card.hold();
    bench.session.add(&bench.files(&["a.m4a"]));
    assert!(bench.settle().can_start);
    assert_eq!(card.asked.load(Ordering::SeqCst), 0, "no video yet");
    bench.session.add(&bench.files(&["film.mp4"]));
    let view = bench.session.view();
    let video = &view.groups[1];
    assert!(video.waiting && video.formats.is_empty(), "{video:?}");
    assert_eq!(video.choice.format, Format::Mp4, "what was saved");
    assert!(!view.groups[0].waiting);
    assert!(view.scanning && !view.can_start);
    assert_eq!(bench.session.start(), Start::Empty);
    card.open();
    let view = bench.until(|view| !view.scanning);
    assert!(!view.groups[1].waiting);
    assert_eq!(view.groups[1].formats, VIDEOS);
    assert!(view.can_start);
    bench.session.add(&bench.files(&["more.mp4"]));
    assert_eq!(card.asked.load(Ordering::SeqCst), 1);
}

#[test]
fn a_panel_opened_on_a_video_asks_about_the_card() {
    let (mut bench, card) = video_bench(None);
    let files = bench.files(&["film.mp4"]);
    bench.session.panel_opened(Some(&files[0]));
    assert_eq!(bench.settle().groups[0].formats, VIDEOS);
    assert_eq!(card.asked.load(Ordering::SeqCst), 1);
    // A card that was found stays known.
    bench.session.panel_closed();
    bench.session.panel_opened(Some(&files[0]));
    assert!(!bench.session.view().scanning);
    assert_eq!(card.asked.load(Ordering::SeqCst), 1);
}

#[test]
fn a_card_not_found_is_asked_about_again_at_the_next_opening() {
    let (mut bench, card) = video_bench(None);
    card.answers(EncoderCaps::default());
    let files = bench.files(&["film.mp4"]);
    bench.session.panel_opened(Some(&files[0]));
    bench.settle();
    bench.session.panel_closed();
    bench.session.panel_opened(Some(&files[0]));
    // The answer had stays until the new one.
    let view = bench.session.view();
    assert!(!view.groups[0].waiting && view.can_start);
    let deadline = Instant::now() + LONGEST;
    while card.asked.load(Ordering::SeqCst) < 2 {
        assert!(Instant::now() < deadline, "not asked again");
        thread::yield_now();
    }
}

#[test]
fn the_videos_copied_are_counted_once_all_are_read() {
    with_mpv(|lib| {
        let (mut bench, _) = video_bench(Some(lib));
        let songs = bench.files(&["a.m4a"]);
        let films = [film(&bench, "one.mov"), film(&bench, "two.mov")];
        bench.session.add(&songs);
        bench.session.add(&films);
        let view = bench.until(|view| view.groups.iter().any(|g| g.copied == 2));
        assert_eq!(view.groups[0].copied, 0, "not of sounds");
        bench.session.set_quality(Kind::Video, Quality::Medium);
        assert_eq!(bench.session.view().groups[1].copied, 0);
        bench.session.set_quality(Kind::Video, Quality::High);
        bench.session.choose(Kind::Video, Format::Mkv);
        assert_eq!(bench.session.view().groups[1].copied, 2);
        bench.session.choose(Kind::Video, Format::Wav);
        assert_eq!(bench.session.view().groups[1].copied, 0, "only the sound");
    });
}

#[test]
fn what_was_made_without_the_card_is_told_only_where_there_is_one() {
    for (found, said) in [(CARD, 2), (EncoderCaps::default(), 0)] {
        let (mut bench, card) = video_bench(None);
        card.answers(found);
        bench.session.add(&bench.files(&["film.mp4"]));
        bench.settle();
        bench.session.finish(Summary {
            without_card: 2,
            ..Summary::default()
        });
        let Phase::Done(summary) = bench.session.view().phase else {
            panic!("not done");
        };
        assert_eq!(summary.without_card, said, "{found:?}");
    }
}

#[test]
fn a_session_that_is_gone_no_longer_waits_for_the_card() {
    let (mut bench, card) = video_bench(None);
    card.hold();
    bench.session.add(&bench.files(&["film.mp4"]));
    let deadline = Instant::now() + LONGEST;
    while card.asked.load(Ordering::SeqCst) < 1 {
        assert!(Instant::now() < deadline, "not asked");
        thread::yield_now();
    }
    drop(bench);
    // The thread that asks holds the card too.
    while Arc::strong_count(&card) > 1 {
        assert!(Instant::now() < deadline, "still waiting");
        thread::yield_now();
    }
}

/// The panel may be open for hours before a batch starts.
#[test]
fn a_batch_asks_anew_how_much_memory_is_free() {
    use crate::common::memory::Memory;
    use crate::convert::video::memory::Room;
    let old = Room {
        processors: 0,
        memory: Some(Memory { total: 1, free: 1 }),
    };
    let known = Known {
        writer: Arc::new(Fake::default()),
        capabilities: Capabilities {
            room: old,
            ..Fake::default().capabilities().unwrap()
        },
    };
    let found = known.capabilities().unwrap();
    assert_eq!(found.encoders, known.capabilities.encoders);
    assert_eq!(found.room.processors, Room::now().processors);
    assert_ne!(found.room.memory, old.memory);
}

/// Gives the file listed first two sound tracks, as if its header had been read: stereo as stream
/// 0, the default, and six channels as stream 1, which only an MP3 of that track loses.
fn read_with_two_tracks(session: &mut Session) {
    let mut facts = MediaFacts {
        videos: Vec::new(),
        subtitles: Vec::new(),
        media: CastMedia {
            container: Container::Matroska,
            duration: Some(10.0),
            video: None,
            audio: Vec::new(),
            subtitles: Vec::new(),
        },
        audio: Vec::new(),
        cover: None,
        tags: Vec::new(),
        tags_cut: false,
        chapters: Vec::new(),
        bytes: 160_000,
        video_facts: VideoFacts::default(),
    };
    for (ff_index, channels) in [(0, 2), (1, 6)] {
        facts.media.audio.push(AudioStream {
            id: ff_index + 1,
            ff_index: Some(ff_index),
            codec: AudioCodec::Flac,
            channels,
            default: ff_index == 0,
        });
        facts.audio.push(AudioFacts {
            ff_index,
            codec_name: "flac".into(),
            sample_rate: 44_100,
            layout: None,
            depth: 16,
            language: None,
            title: None,
            delay: Duration::ZERO,
            over_24_bits: false,
            bitrate: None,
        });
    }
    session.capabilities = Some(Capabilities::from_lists(
        " A....D libmp3lame x\n",
        "  E  mp3 x\n",
    ));
    session.choose(Kind::Audio, Format::Mp3);
    session.files[0].read = Some(Some(Facts::Media(Box::new(facts))));
    session.recount();
}

/// Tells the session that the track of six channels of `path` is heard.
fn hear_surround(session: &mut Session, path: PathBuf) {
    session.set_open_file(Some((vec![path], Some(1))));
}

fn surround_lost(view: &View) -> bool {
    view.warnings
        == [Warning {
            loss: Loss::Channels,
            files: 1,
        }]
}

/// The same file by a name its listing does not have, without going through another folder.
fn spelled_otherwise(path: &Path) -> PathBuf {
    if cfg!(any(windows, target_os = "macos")) {
        let name = path.file_name().unwrap().to_string_lossy().to_uppercase();
        path.with_file_name(name)
    } else {
        path.to_path_buf()
    }
}

#[test]
fn the_open_file_is_told_without_waiting_for_a_folder_that_never_answers() {
    let (mut bench, held) = held(None);
    bench.session.patience = Duration::ZERO;
    let files = bench.files(&["r-dead/song.m4a"]);
    bench.session.add(&files);
    held.asked(1);
    bench.session.poll();
    read_with_two_tracks(&mut bench.session);
    assert!(bench.session.view().warnings.is_empty());
    let before = Instant::now();
    hear_surround(&mut bench.session, spelled_otherwise(&files[0]));
    assert!(before.elapsed() < Duration::from_secs(5), "waited");
    assert!(surround_lost(&bench.session.view()));
    held.open("r-dead");
}

#[test]
fn a_slow_folder_of_the_open_file_is_matched_when_it_answers() {
    let (mut bench, held) = held(None);
    let files = bench.files(&["real/song.m4a"]);
    let name = bench.dir.path().join("r-linked");
    link(&bench.dir.path().join("real"), &name);
    bench.session.add(&files);
    bench.settle();
    read_with_two_tracks(&mut bench.session);
    let before = Instant::now();
    hear_surround(&mut bench.session, name.join("song.m4a"));
    assert!(before.elapsed() < Duration::from_secs(5), "waited");
    held.asked(1);
    assert!(bench.session.view().warnings.is_empty());
    held.open("r-linked");
    bench.until(surround_lost);
}

#[test]
fn convert_waits_for_the_folder_of_the_open_file() {
    let (mut bench, held) = held(None);
    let files = bench.files(&["real/song.m4a"]);
    let name = bench.dir.path().join("r-linked");
    link(&bench.dir.path().join("real"), &name);
    bench.session.add(&files);
    bench.settle();
    read_with_two_tracks(&mut bench.session);
    hear_surround(&mut bench.session, name.join("song.m4a"));
    assert_eq!(bench.session.start(), Start::Checking);
    let answers = bench.answers();
    arrive(&answers, 1);
    bench.session.poll();
    assert!(!bench.session.running());
    held.open("r-linked");
    bench.until(|view| !matches!(view.phase, Phase::Choosing));
}

#[test]
fn the_losses_are_counted_again_when_a_file_is_resolved() {
    let (mut bench, held) = held(None);
    bench.files(&["real/song.m4a"]);
    let name = bench.dir.path().join("r-linked");
    link(&bench.dir.path().join("real"), &name);
    bench.session.add(&[name.join("song.m4a")]);
    read_with_two_tracks(&mut bench.session);
    hear_surround(&mut bench.session, bench.dir.path().join("real/song.m4a"));
    assert!(bench.session.view().warnings.is_empty());
    held.open("r-linked");
    bench.until(surround_lost);
}

#[test]
fn an_open_file_no_listed_one_is_named_like_is_not_asked_about() {
    let (mut bench, held) = held(None);
    let files = bench.files(&["music/song.m4a"]);
    bench.session.add(&files);
    bench.settle();
    // Films open one after the other on a share that does not answer.
    for n in 0..3 {
        let film = bench.dir.path().join(format!("r-dead{n}/film.mkv"));
        bench.session.set_open_file(Some((vec![film], Some(1))));
    }
    let before = Instant::now();
    assert_eq!(bench.start(), Start::Started);
    assert!(before.elapsed() < bench.session.patience, "waited");
    assert!(lock(&held.asked).is_empty());
}

#[test]
fn an_open_file_already_listed_by_its_name_is_not_asked_about() {
    let (mut bench, held) = held(None);
    let files = bench.files(&["r-dead/song.m4a"]);
    bench.session.patience = Duration::ZERO;
    bench.session.add(&files);
    held.asked(1);
    hear_surround(&mut bench.session, files[0].clone());
    // A question would be asked on another thread.
    thread::sleep(Duration::from_millis(100));
    assert_eq!(lock(&held.asked).len(), 1);
    held.open("r-dead");
}

#[test]
fn a_folder_of_the_open_file_given_up_is_asked_again_at_the_press() {
    let (mut bench, held) = held(None);
    let files = bench.files(&["real/song.m4a"]);
    let name = bench.dir.path().join("r-linked");
    link(&bench.dir.path().join("real"), &name);
    bench.session.add(&files);
    bench.settle();
    read_with_two_tracks(&mut bench.session);
    bench.session.patience = Duration::from_millis(200);
    hear_surround(&mut bench.session, name.join("song.m4a"));
    held.asked(1);
    thread::sleep(Duration::from_millis(300));
    bench.session.poll();
    bench.session.patience = LONGEST;
    bench.session.resolve_limit = LONGEST;
    assert_eq!(bench.session.start(), Start::Checking);
    held.asked(2);
    assert!(!bench.session.running());
    held.open("r-linked");
    bench.until(|view| !matches!(view.phase, Phase::Choosing));
    assert!(bench.session.open.as_ref().unwrap().waits.is_empty());
}

#[test]
fn a_folder_of_the_open_file_that_never_answers_holds_convert_for_the_limit_only() {
    let (mut bench, held) = held(None);
    let files = bench.files(&["real/song.m4a"]);
    bench.session.add(&files);
    bench.settle();
    bench.session.patience = Duration::from_millis(200);
    let open = bench.dir.path().join("r-dead/song.m4a");
    bench.session.set_open_file(Some((vec![open], Some(1))));
    held.asked(1);
    let before = Instant::now();
    assert_eq!(bench.session.start(), Start::Checking);
    bench.until(|view| !matches!(view.phase, Phase::Choosing));
    assert!(before.elapsed() < LONGEST / 2, "{:?}", before.elapsed());
    held.open("r-dead");
}

#[test]
fn a_size_is_chosen_for_each_kind() {
    let mut bench = Bench::ready(None);
    bench.session.add(&bench.files(&["a.png"]));
    bench.settle();
    bench.session.set_size(Kind::Picture, Size::Hd);
    let choices = bench.session.saved().choices;
    assert_eq!(choices.picture.size, Size::Hd);
    assert_eq!(choices.video.size, Size::Original);
    assert_eq!(bench.session.view().groups[0].choice.size, Size::Hd);
}

#[test]
fn the_session_takes_the_choices_of_the_panel() {
    let mut bench = Bench::ready(None);
    bench.session.add(&bench.files(&["a.png"]));
    bench.settle();
    for outcome in [
        Outcome::Choose(Kind::Picture, Format::Jpg),
        Outcome::Quality(Kind::Picture, Quality::Small),
        Outcome::Size(Kind::Picture, Size::Custom(800)),
    ] {
        assert!(bench.session.take(&outcome), "{outcome:?}");
    }
    let choice = bench.session.saved().choices.picture;
    assert_eq!(
        (choice.format, choice.quality, choice.size),
        (Format::Jpg, Quality::Small, Size::Custom(800))
    );
    let folder = Destination::Folder(bench.dir.path().to_path_buf());
    bench.session.set_destination(folder);
    assert!(bench.session.take(&Outcome::Beside));
    assert_eq!(bench.session.saved().folder, None);
    let before = bench.session.saved();
    assert!(bench.session.take(&Outcome::Cancel));
    for outcome in [Outcome::None, Outcome::ChooseFolder, Outcome::Convert] {
        assert!(!bench.session.take(&outcome), "{outcome:?}");
    }
    assert_eq!(bench.session.saved(), before);
    assert!(!bench.session.running());
    assert!(bench.session.take(&Outcome::Again));
    assert!(bench.session.view().groups.is_empty());
    assert_eq!(bench.session.saved(), before);
}
