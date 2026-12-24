use std::fs;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use super::*;
use crate::convert::plan::Task;
use crate::convert::{Format, libmpv};

/// A second of sound with two chapters, so that a WAV of it has a loss to report.
const SONG: &[u8] = include_bytes!("../../../tests/fixtures/convert/chapters.m4a");
const LONGEST: Duration = Duration::from_secs(30);

/// A writer that makes every file, except: sources named `wait` last until a cancel, and nothing
/// can be written into a folder named `locked`.
#[derive(Default)]
struct Fake {
    /// Asking what can be written lasts until this is opened.
    gate: Option<Arc<(Mutex<bool>, Condvar)>>,
    /// Told of each file the writer starts on.
    started: Mutex<Option<Sender<PathBuf>>>,
}

impl Writer for Fake {
    fn capabilities(&self) -> Result<Capabilities, Failure> {
        if let Some(gate) = &self.gate {
            let open = lock(&gate.0);
            let _ = gate.1.wait_timeout_while(open, LONGEST, |open| !*open);
        }
        Ok(Capabilities::from_lists(
            " A....D pcm_s16le x\n",
            "  E  wav x\n",
        ))
    }

    fn write(
        &self,
        _task: &Task,
        source: &Path,
        output: &Path,
        cancel: &AtomicBool,
        _on_time: &(dyn Fn(f64) + Sync),
    ) -> Result<(), Failure> {
        if let Some(started) = lock(&self.started).as_ref() {
            let _ = started.send(source.to_path_buf());
        }
        if output.parent().is_some_and(|dir| dir.ends_with("locked")) {
            return Err(Failure::CannotWrite);
        }
        fs::write(output, b"part").unwrap();
        if source.file_stem().is_some_and(|stem| stem == "wait") {
            let deadline = Instant::now() + LONGEST;
            while !cancel.load(Ordering::SeqCst) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(2));
            }
            return Err(Failure::Cancelled);
        }
        fs::write(output, b"made").unwrap();
        Ok(())
    }
}

/// A session, a folder of sources and what wakes the application.
struct Bench {
    dir: tempfile::TempDir,
    cache: tempfile::TempDir,
    session: Session,
    woken: Receiver<()>,
    notices: Vec<Notice>,
}

impl Bench {
    fn new(fake: Fake, saved: Saved, mpv: Option<Arc<MpvLib>>) -> Bench {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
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
            dir,
            cache,
            session,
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
        PathBuf::from(r"\\server\share\a.mp3"),
    ]);
    assert_eq!(added, Added { new: 1, refused: 4 });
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
    let view = bench.until(|view| view.can_start);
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
    thread::sleep(Duration::from_millis(100));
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
        assert_eq!(bench.session.start(), Start::Started);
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
        // A new list after the end.
        bench.session.add(&files[..1]);
        let view = bench.session.view();
        assert_eq!(view.phase, Phase::Choosing);
        assert_eq!(counts(&view), [(Kind::Audio, 1)]);
    });
}

#[test]
fn files_cannot_be_added_while_running() {
    with_mpv(|lib| {
        let mut bench = Bench::ready(Some(lib));
        let files = bench.files(&["wait.m4a", "other/late.m4a"]);
        bench.session.add(&files[..1]);
        assert_eq!(bench.session.start(), Start::Started);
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
        assert_eq!(bench.session.start(), Start::Started);
        let summary = bench.done();
        assert_eq!((summary.made.len(), summary.failed.len()), (1, 2));
        assert!(bench.session.view().needs_folder);
        assert_eq!(bench.session.start(), Start::NeedsFolder);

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
        assert_eq!(bench.session.start(), Start::NeedsFolder);
        bench
            .session
            .set_destination(Destination::Folder(out.clone()));
        assert_eq!(bench.session.start(), Start::Started);
        let summary = bench.done();
        assert_eq!((summary.made.len(), summary.failed.len()), (2, 0));
        assert!(!bench.session.view().needs_folder);
        assert_eq!(made_in(&out), ["three.wav", "two.wav"]);
        assert_eq!(made_in(&bench.dir.path().join("free")), ["one.wav"]);
    });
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
    let start = bench.session.start();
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
            quality: Quality::Medium
        }
    );
    // Nothing writes pictures yet.
    assert!(view.groups[1].formats.is_empty());
    assert!(view.can_start);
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
    let view = bench.until(|view| view.ready);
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
        assert_eq!(bench.session.start(), Start::Started);
        writing.recv_timeout(LONGEST).unwrap();
        let Bench {
            dir,
            cache,
            session,
            ..
        } = bench;
        drop(session);
        assert!(made_in(dir.path()).is_empty());
        drop(cache);
    });
}
