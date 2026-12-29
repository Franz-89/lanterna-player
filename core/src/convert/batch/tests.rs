use std::fs;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Barrier, Condvar, Mutex};
use std::time::Instant;

use super::*;
use crate::cast::media::{Container, Hdr, VideoCodec};
use crate::common::process::ENOUGH;
use crate::common::test_folder::{Last, TestFolder};
use crate::convert::paths;
use crate::convert::video::memory::Threads;
use crate::convert::video::quality::Encoder;
use crate::convert::video::{Deinterlace, VideoAction, VideoEncode};
use crate::convert::{Format, Refusal, libmpv};
use crate::media::encoders::{HwEncoder, OutVideo};

mod card;

/// A second of sound with two chapters, so that a WAV of it has a loss to report.
const SONG: &[u8] = include_bytes!("../../../tests/fixtures/convert/chapters.m4a");
/// Sounds whose duration is unknown or far too short: 10 s, 10 s and 20 s long.
const UNSURE: [(&str, &[u8]); 3] = [
    (
        "flac",
        include_bytes!("../../../tests/fixtures/convert/nototal.flac"),
    ),
    (
        "webm",
        include_bytes!("../../../tests/fixtures/convert/nototal.webm"),
    ),
    (
        "mp3",
        include_bytes!("../../../tests/fixtures/convert/loudfirst.mp3"),
    ),
];
const LONGEST: Duration = Duration::from_secs(30);

/// What the fake writer does is told by the name of the source: `fail`, `full`, `vanish` (the
/// source is removed under it), `removed` (the same, and it says it has made the file), `panic`,
/// `wait` (writes a part, then waits for a cancel), `short` (says it got only 0.2 s far),
/// `undecoded` (says that some of the source could not be read), `tagged` (the same, and all its
/// sound decodes), `late` (waits for a cancel, then says it has made the file), `stuck` (does not
/// heed a cancel), `step` (reports the times it is sent), `eject` (the folder written into is
/// removed, and it says it has made the file), `unplug` (the same, and it fails), `both` (source
/// and folder are removed); any other is made.
#[derive(Default)]
struct Fake {
    room: Option<u64>,
    /// Asking what can be written panics.
    broken: bool,
    /// Told each time the writer has started on a file.
    started: Mutex<Option<Sender<PathBuf>>>,
    steps: Mutex<Option<(Receiver<f64>, Sender<()>)>>,
    /// Both writes of a batch of two wait for each other.
    together: Option<Barrier>,
    /// How many writes are running, and the most there have been.
    busy: Option<Arc<(AtomicUsize, AtomicUsize)>>,
    /// The writes wait for a song and a picture to be in one at the same moment.
    meet: Option<Arc<Meeting>>,
    /// The names of the sources written and each `close`, in their order.
    order: Arc<Mutex<Vec<String>>>,
    /// The name of the file at this place is not given out until told, or the other end is
    /// dropped.
    held_name: Option<(usize, Mutex<Receiver<()>>)>,
    /// Each file about to be read is told, and waits to be let through, or for the other end to be
    /// dropped.
    held_reads: Option<(Sender<usize>, Mutex<Receiver<()>>)>,
}

/// The extensions of the sources being written, and whether a song and a picture have been there
/// together.
#[derive(Default)]
struct Meeting(Mutex<(Vec<String>, bool)>, Condvar);

impl Writer for Fake {
    fn reading(&self, index: usize) {
        if let Some((told, gate)) = &self.held_reads {
            let _ = told.send(index);
            let _ = lock(gate).recv();
        }
    }

    fn capabilities(&self) -> Result<Capabilities, Failure> {
        assert!(!self.broken, "the capabilities are broken");
        Ok(Capabilities::from_lists(
            " A....D pcm_s16le x\n A....D pcm_s24le x\n",
            "  E  wav x\n",
        ))
    }

    fn write(
        &self,
        _task: &Task,
        source: &Path,
        output: &Path,
        cancel: &AtomicBool,
        on_time: &(dyn Fn(f64) + Sync),
    ) -> Result<Vec<Loss>, Unmade> {
        let name = source.file_name().unwrap().to_string_lossy().into_owned();
        lock(&self.order).push(name);
        if let Some(started) = lock(&self.started).as_ref() {
            let _ = started.send(source.to_path_buf());
        }
        if let Some(together) = &self.together {
            together.wait();
        }
        if let Some(busy) = &self.busy {
            let now = busy.0.fetch_add(1, Ordering::SeqCst) + 1;
            busy.1.fetch_max(now, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(30));
            busy.0.fetch_sub(1, Ordering::SeqCst);
        }
        if let Some(meet) = &self.meet {
            let kind = source.extension().unwrap().to_string_lossy().into_owned();
            let mut now = lock(&meet.0);
            now.0.push(kind.clone());
            now.1 |= now.0.iter().any(|k| k == "m4a") && now.0.iter().any(|k| k == "png");
            meet.1.notify_all();
            let (mut now, _) = meet
                .1
                .wait_timeout_while(now, Duration::from_secs(5), |now| !now.1)
                .unwrap();
            let at = now.0.iter().position(|k| *k == kind).unwrap();
            now.0.remove(at);
        }
        let wait_for_cancel = || {
            let deadline = Instant::now() + LONGEST;
            while !cancel.load(Ordering::SeqCst) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(2));
            }
        };
        fs::write(output, b"part").unwrap();
        match source.file_stem().unwrap().to_str().unwrap() {
            "fail" => return Err(Failure::Tool("broken".into()).into()),
            "full" => return Err(Failure::DiskFull.into()),
            "vanish" => {
                fs::remove_file(source).unwrap();
                return Err(Failure::Tool("cannot open the input".into()).into());
            }
            "panic" => panic!("the writer panics"),
            "wait" | "wait2" => {
                on_time(0.5);
                wait_for_cancel();
                return Err(Failure::Cancelled.into());
            }
            "removed" => fs::remove_file(source).unwrap(),
            gone @ ("eject" | "unplug" | "both") => {
                if gone == "both" {
                    fs::remove_file(source).unwrap();
                }
                fs::remove_dir_all(output.parent().unwrap()).unwrap();
                return match gone {
                    "unplug" => Err(Failure::Tool("cannot write the output".into()).into()),
                    _ => Ok(Vec::new()),
                };
            }
            "late" => wait_for_cancel(),
            "stuck" => thread::sleep(Duration::from_secs(5)),
            "step" => {
                let (times, told) = lock(&self.steps).take().unwrap();
                for time in times {
                    on_time(time);
                    let _ = told.send(());
                }
            }
            "short" => on_time(0.2),
            "undecoded" | "tagged" => return Ok(vec![Loss::Damaged]),
            _ => {}
        }
        fs::write(output, b"made").unwrap();
        // What only the writing can find, such as a cover too large.
        Ok(match source.file_stem().unwrap().to_str().unwrap() {
            "uncovered" => vec![Loss::Cover],
            "known" => vec![Loss::Chapters],
            _ => Vec::new(),
        })
    }

    fn close(&self) {
        lock(&self.order).push("close".into());
    }

    fn naming(&self, index: usize) {
        if let Some((held, told)) = &self.held_name
            && *held == index
        {
            let _ = lock(told).recv_timeout(LONGEST);
        }
    }

    fn decoded(&self, source: &Path, _: i64, _: &AtomicBool) -> Option<f64> {
        (source.file_stem().unwrap() == "tagged").then_some(1.0)
    }

    fn free_space(&self, _: &Path) -> Option<u64> {
        self.room
    }
}

/// A folder of sources, a cache folder and the queue of one batch.
struct Bench {
    /// The threads of a batch go on for a moment after its summary, and after it is dropped.
    tools: Last<Tools>,
    dir: TestFolder,
    cache: TestFolder,
    events: Arc<EventQueue<Event>>,
    woken: Receiver<()>,
    seen: Vec<Event>,
}

impl Bench {
    fn new(mpv: Option<Arc<MpvLib>>) -> Bench {
        let events = EventQueue::new();
        let (wake, woken) = channel();
        events.set_waker(move || {
            let _ = wake.send(());
        });
        let cache = TestFolder::new();
        let tools = Tools {
            ffmpeg: None,
            mpv,
            cache_dir: cache.path().to_path_buf(),
        };
        Bench {
            tools: Last(Arc::new(tools)),
            dir: TestFolder::new(),
            cache,
            events,
            woken,
            seen: Vec::new(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The sources `<name>.m4a`, made now.
    fn songs(&self, names: &[&str]) -> Vec<(PathBuf, Kind)> {
        names
            .iter()
            .map(|name| {
                let path = self.path(&format!("{name}.m4a"));
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(&path, SONG).unwrap();
                (path, Kind::Audio)
            })
            .collect()
    }

    fn tools(&self) -> Arc<Tools> {
        Arc::clone(&self.tools)
    }

    /// A batch with `workers` for pictures and songs, writing beside the sources.
    fn start(&self, files: Vec<(PathBuf, Kind)>, fake: Fake, workers: usize) -> Batch {
        self.start_to(files, fake, workers, Destination::Beside)
    }

    fn start_to(
        &self,
        files: Vec<(PathBuf, Kind)>,
        fake: Fake,
        workers: usize,
        dest: Destination,
    ) -> Batch {
        let limits = Limits {
            light: workers,
            ..Limits::for_processors(1)
        };
        Batch::start_with(
            Arc::new(fake),
            limits,
            files,
            wav().into(),
            dest,
            self.tools(),
            Arc::clone(&self.events),
        )
    }

    /// Waits for the one summary, which is the last event.
    fn summary(&mut self) -> Summary {
        let deadline = Instant::now() + LONGEST;
        loop {
            self.seen.extend(self.events.take());
            if let Some(Event::Finished(summary)) = self.seen.last() {
                let summary = summary.clone();
                let finished = |e: &&Event| matches!(e, Event::Finished(_));
                assert_eq!(self.seen.iter().filter(finished).count(), 1);
                return summary;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "the batch does not end: {:?}", self.seen);
            let _ = self.woken.recv_timeout(left);
        }
    }

    /// Nothing more arrives after the summary.
    fn nothing_more(&self) {
        thread::sleep(Duration::from_millis(150));
        assert_eq!(self.events.take(), []);
    }

    /// The names in the folder of the sources, sorted.
    fn listing(&self) -> Vec<String> {
        listing(self.dir.path())
    }

    fn journals(&self) -> Vec<String> {
        listing(&self.cache.path().join("convert"))
    }
}

fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort_unstable();
    names
}

fn wav() -> Choices {
    Choices {
        audio: Choice {
            format: Format::Wav,
            quality: Quality::High,
            size: Default::default(),
        },
        ..Choices::default()
    }
}

/// Every file of the list is in one field of the summary.
fn assert_all_counted(summary: &Summary, total: usize) {
    let counted = summary.made.len() + summary.failed.len() + summary.skipped + summary.left;
    assert_eq!(counted, total, "{summary:?}");
}

/// Runs `body` with the real libmpv, which reads the sources.
fn with_mpv(body: impl FnOnce(Bench) + Send + 'static) {
    libmpv::run_mpv(120, |dll| {
        body(Bench::new(Some(MpvLib::load(&dll).unwrap())))
    });
}

fn told() -> (Fake, Receiver<PathBuf>) {
    let (send, receive) = channel();
    let fake = Fake {
        started: Mutex::new(Some(send)),
        ..Fake::default()
    };
    (fake, receive)
}

#[test]
fn what_only_the_writing_finds_lost_is_told_too() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["uncovered"]);
        let _batch = bench.start(files, Fake::default(), 1);
        let source = bench.path("uncovered.m4a");
        assert_eq!(
            bench.summary().lost,
            [(source.clone(), Loss::Chapters), (source, Loss::Cover)]
        );
    });
}

#[test]
fn a_loss_found_again_by_the_writing_is_told_once() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["known"]);
        let _batch = bench.start(files, Fake::default(), 1);
        assert_eq!(
            bench.summary().lost,
            [(bench.path("known.m4a"), Loss::Chapters)]
        );
    });
}

#[test]
fn a_failure_does_not_stop_the_others() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["a", "fail", "b"]);
        let batch = bench.start(files, Fake::default(), 2);
        let summary = bench.summary();
        assert_eq!(summary.made, [bench.path("a.wav"), bench.path("b.wav")]);
        assert_eq!(
            summary.failed,
            [(bench.path("fail.m4a"), Failure::Tool("broken".into()))]
        );
        // Losses are told only of the files that were made.
        assert_eq!(
            summary.lost,
            [
                (bench.path("a.m4a"), Loss::Chapters),
                (bench.path("b.m4a"), Loss::Chapters)
            ]
        );
        assert!(!summary.cancelled);
        assert_eq!(
            (summary.skipped, summary.not_smaller, summary.left),
            (0, 0, 0)
        );
        assert_all_counted(&summary, 3);
        assert_eq!(
            bench.listing(),
            ["a.m4a", "a.wav", "b.m4a", "b.wav", "fail.m4a"]
        );
        assert_eq!(bench.journals(), [] as [&str; 0]);
        let progress = batch.progress();
        assert_eq!((progress.done, progress.total), (3, 3));
        assert_eq!((progress.share, progress.current), (1.0, None));
        batch.cancel();
        drop(batch);
        bench.nothing_more();
    });
}

#[test]
fn a_missing_file_fails_alone() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["a", "gone", "b"]);
        fs::remove_file(&files[1].0).unwrap();
        let _batch = bench.start(files, Fake::default(), 1);
        let summary = bench.summary();
        assert_eq!(summary.made.len(), 2);
        assert_eq!(summary.failed, [(bench.path("gone.m4a"), Failure::Missing)]);
    });
}

#[test]
fn a_source_removed_during_the_work_is_missing() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["vanish", "a"]);
        let _batch = bench.start(files, Fake::default(), 1);
        let summary = bench.summary();
        assert_eq!(summary.made, [bench.path("a.wav")]);
        assert_eq!(
            summary.failed,
            [(bench.path("vanish.m4a"), Failure::Missing)]
        );
    });
}

#[test]
fn a_source_gone_when_the_writer_ends_well_is_missing() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["removed", "a"]);
        let _batch = bench.start(files, Fake::default(), 1);
        let summary = bench.summary();
        assert_eq!(summary.made, [bench.path("a.wav")]);
        assert_eq!(
            summary.failed,
            [(bench.path("removed.m4a"), Failure::Missing)]
        );
        assert_eq!(bench.listing(), ["a.m4a", "a.wav"]);
    });
}

#[test]
fn a_file_of_the_format_is_skipped_and_one_that_is_no_media_is_refused() {
    with_mpv(|mut bench| {
        let done = bench.path("done.wav");
        // A tenth of a second of silence, 8 kHz mono.
        let mut bytes = b"RIFF\x64\x06\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
        bytes.extend(b"\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x40\x06\0\0");
        bytes.resize(bytes.len() + 1600, 0);
        fs::write(&done, bytes).unwrap();
        let text = bench.path("text.m4a");
        fs::write(&text, b"words").unwrap();
        let files = vec![(done, Kind::Audio), (text.clone(), Kind::Audio)];
        let _batch = bench.start(files, Fake::default(), 1);
        let summary = bench.summary();
        assert_eq!(summary.skipped, 1);
        assert_eq!(
            summary.failed,
            [(text, Failure::Refused(Refusal::NotMedia))]
        );
        assert_eq!(summary.made, [] as [PathBuf; 0]);
    });
}

#[test]
fn a_full_disk_stops_the_batch() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["a", "full", "b"]);
        let batch = bench.start(files, Fake::default(), 1);
        let summary = bench.summary();
        assert_eq!(summary.made, [bench.path("a.wav")]);
        assert_eq!(
            summary.failed,
            [(bench.path("full.m4a"), Failure::DiskFull)]
        );
        assert!(!summary.cancelled);
        assert_eq!(summary.left, 1);
        assert_all_counted(&summary, 3);
        assert_eq!(bench.listing(), ["a.m4a", "a.wav", "b.m4a", "full.m4a"]);
        let progress = batch.progress();
        assert_eq!((progress.done, progress.total, progress.share), (2, 3, 1.0));
    });
}

#[test]
fn a_disk_with_no_room_is_not_written_to() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["a", "b"]);
        let (mut fake, started) = told();
        // Less than the margin alone.
        fake.room = Some(MARGIN - 1);
        let _batch = bench.start(files, fake, 1);
        let summary = bench.summary();
        assert_eq!(summary.failed, [(bench.path("a.m4a"), Failure::DiskFull)]);
        assert!(started.try_recv().is_err());
        assert_eq!(bench.listing(), ["a.m4a", "b.m4a"]);
    });
}

#[test]
fn the_room_asked_for_takes_in_the_estimate() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["a"]);
        // Room for the margin, and not for the second of sound of the file.
        let fake = Fake {
            room: Some(MARGIN + 1000),
            ..Fake::default()
        };
        let _batch = bench.start(files, fake, 1);
        assert_eq!(bench.summary().failed[0].1, Failure::DiskFull);
    });
}

#[test]
fn cancel_leaves_no_file() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["wait", "wait2", "c"]);
        let (fake, started) = told();
        let batch = bench.start(files, fake, 2);
        for _ in 0..2 {
            started.recv_timeout(LONGEST).unwrap();
        }
        batch.cancel();
        let summary = bench.summary();
        assert!(summary.cancelled);
        assert_eq!(summary.left, 3);
        assert_all_counted(&summary, 3);
        assert_eq!(summary.made, [] as [PathBuf; 0]);
        assert_eq!(summary.failed, []);
        assert_eq!(summary.lost, []);
        assert_eq!(bench.listing(), ["c.m4a", "wait.m4a", "wait2.m4a"]);
        assert_eq!(bench.journals(), [] as [&str; 0]);
    });
}

#[test]
fn cancel_before_the_first_file_gives_one_summary() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["wait", "a"]);
        let batch = bench.start(files, Fake::default(), 1);
        batch.cancel();
        batch.cancel();
        let summary = bench.summary();
        assert!(summary.cancelled);
        assert_eq!(summary.made, [] as [PathBuf; 0]);
        assert_eq!(bench.listing(), ["a.m4a", "wait.m4a"]);
        bench.nothing_more();
    });
}

#[test]
fn cancel_at_the_last_file_gives_one_summary() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["a", "late"]);
        let (fake, started) = told();
        let batch = bench.start(files, fake, 1);
        for _ in 0..2 {
            started.recv_timeout(LONGEST).unwrap();
        }
        batch.cancel();
        let summary = bench.summary();
        // What was finished stays; what was under way is not kept, even if the writer ends it.
        assert!(summary.cancelled);
        assert_eq!(summary.made, [bench.path("a.wav")]);
        assert_eq!(bench.listing(), ["a.m4a", "a.wav", "late.m4a"]);
        batch.cancel();
        bench.nothing_more();
    });
}

#[test]
fn a_panic_is_a_failure() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["a", "panic", "b"]);
        let _batch = bench.start(files, Fake::default(), 1);
        let summary = bench.summary();
        assert_eq!(summary.made.len(), 2);
        assert_eq!(summary.failed.len(), 1);
        assert_eq!(summary.failed[0].0, bench.path("panic.m4a"));
        assert!(matches!(summary.failed[0].1, Failure::Tool(_)));
        assert_eq!(
            bench.listing(),
            ["a.m4a", "a.wav", "b.m4a", "b.wav", "panic.m4a"]
        );
        assert_eq!(bench.journals(), [] as [&str; 0]);
    });
}

#[test]
fn a_panic_outside_the_writer_is_a_failure_of_each_file() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["a", "b"]);
        let fake = Fake {
            broken: true,
            ..Fake::default()
        };
        let _batch = bench.start(files, fake, 2);
        let summary = bench.summary();
        assert_eq!(summary.failed.len(), 2);
        assert!(!summary.cancelled);
    });
}

#[test]
fn names_follow_the_list_whichever_file_ends_first() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["one/x", "two/x"]);
        let out = bench.path("out");
        fs::create_dir(&out).unwrap();
        let fake = Fake {
            together: Some(Barrier::new(2)),
            ..Fake::default()
        };
        let _batch = bench.start_to(files, fake, 2, Destination::Folder(out.clone()));
        let summary = bench.summary();
        assert_eq!(summary.made, [out.join("x.wav"), out.join("x (2).wav")]);
    });
}

/// A writer that holds the name of the second file until the end returned is used or dropped.
fn holding_the_second_name() -> (Fake, Receiver<PathBuf>, Sender<()>) {
    let (release, held) = channel();
    let (mut fake, started) = told();
    fake.held_name = Some((1, Mutex::new(held)));
    (fake, started, release)
}

#[test]
fn the_first_files_run_while_the_later_names_are_given_out() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["one/x", "two/x", "three/x"]);
        let out = bench.path("out");
        fs::create_dir(&out).unwrap();
        let (fake, started, release) = holding_the_second_name();
        let batch = bench.start_to(files, fake, 2, Destination::Folder(out.clone()));
        let first = started.recv_timeout(Duration::from_secs(5));
        assert_eq!(first.ok(), Some(bench.path("one/x.m4a")));
        // The first has its final name before the second is given one.
        let deadline = Instant::now() + LONGEST;
        while batch.progress().done < 1 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(2));
        }
        release.send(()).unwrap();
        let summary = bench.summary();
        let mut made = summary.made;
        made.sort();
        let mut expected = ["x.wav", "x (2).wav", "x (3).wav"].map(|name| out.join(name));
        expected.sort();
        assert_eq!(made, expected);
    });
}

#[test]
fn a_cancel_does_not_wait_for_the_names() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["a", "b", "c"]);
        let (fake, _started, release) = holding_the_second_name();
        let batch = bench.start(files, fake, 2);
        let deadline = Instant::now() + LONGEST;
        while batch.progress().done < 1 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(2));
        }
        let asked = Instant::now();
        batch.cancel();
        let summary = bench.summary();
        assert!(
            asked.elapsed() < Duration::from_secs(5),
            "{:?}",
            asked.elapsed()
        );
        assert!(summary.cancelled);
        assert_eq!((summary.made.len(), summary.left), (1, 2));
        drop(release);
    });
}

/// A writer that reports the times sent through the first end, and says so through the second.
fn stepping() -> (Fake, Receiver<PathBuf>, Sender<f64>, Receiver<()>) {
    let (times, receive) = channel();
    let (answer, answered) = channel();
    let (mut fake, started) = told();
    fake.steps = Mutex::new(Some((receive, answer)));
    (fake, started, times, answered)
}

#[test]
fn the_share_counts_files_equally_and_never_goes_back() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["a", "step"]);
        let (fake, started, times, answered) = stepping();
        let batch = bench.start(files, fake, 1);
        for _ in 0..2 {
            started.recv_timeout(LONGEST).unwrap();
        }
        let step = |time: f64| {
            times.send(time).unwrap();
            answered.recv_timeout(LONGEST).unwrap();
            batch.progress()
        };
        // The second of two files, one second long.
        assert_eq!(batch.progress().share, 0.5);
        assert_eq!(step(0.5).share, 0.75);
        assert_eq!(step(0.2).share, 0.75);
        let past = step(60.0);
        assert!((0.99..1.0).contains(&past.share), "{}", past.share);
        assert_eq!((past.done, past.current), (1, Some(bench.path("step.m4a"))));
        drop(times);
        bench.summary();
        assert_eq!(batch.progress().share, 1.0);
    });
}

#[test]
fn the_share_does_not_go_back_when_a_file_is_cancelled() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["step", "wait"]);
        let (fake, started, times, _answered) = stepping();
        let batch = bench.start(files, fake, 2);
        for _ in 0..2 {
            started.recv_timeout(LONGEST).unwrap();
        }
        let deadline = Instant::now() + LONGEST;
        while batch.progress().share < 0.25 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(2));
        }
        batch.cancel();
        // The other writer is held, so the batch has not ended when this one has.
        while bench.listing().len() > 3 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(2));
        }
        thread::sleep(Duration::from_millis(100));
        assert_eq!(batch.progress().share, 0.25);
        drop(times);
        assert!(bench.summary().cancelled);
    });
}

#[test]
fn a_duration_that_is_unknown_or_too_short_keeps_the_share_below_one() {
    with_mpv(|mut bench| {
        for (extension, bytes) in UNSURE {
            let source = bench.path(&format!("step.{extension}"));
            fs::write(&source, bytes).unwrap();
            let (fake, started, times, answered) = stepping();
            bench.seen.clear();
            let batch = bench.start(vec![(source, Kind::Audio)], fake, 1);
            started.recv_timeout(LONGEST).unwrap();
            let mut share = 0.0;
            for time in [1.0, 9.0, 30.0] {
                times.send(time).unwrap();
                answered.recv_timeout(LONGEST).unwrap();
                let now = batch.progress().share;
                assert!((share..1.0).contains(&now), "{extension}: {now}");
                share = now;
            }
            drop(times);
            assert_eq!(bench.summary().made.len(), 1);
            assert_eq!(batch.progress().share, 1.0);
        }
    });
}

#[test]
fn changed_is_sent_at_most_ten_times_a_second() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["step"]);
        let (times, receive) = channel();
        let (answer, answered) = channel();
        let fake = Fake {
            steps: Mutex::new(Some((receive, answer))),
            ..Fake::default()
        };
        let start = Instant::now();
        let _batch = bench.start(files, fake, 1);
        for step in 1..200 {
            times.send(f64::from(step) / 250.0).unwrap();
            answered.recv_timeout(LONGEST).unwrap();
            thread::sleep(Duration::from_millis(2));
        }
        drop(times);
        bench.summary();
        let most = start.elapsed().as_millis() / 100 + 1;
        let changed = bench.seen.len() - 1;
        assert!(
            (2..=most as usize).contains(&changed),
            "{changed} of {most}"
        );
    });
}

#[test]
fn dropping_a_batch_removes_what_it_was_writing() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["wait"]);
        let (fake, started) = told();
        let batch = bench.start(files, fake, 1);
        started.recv_timeout(LONGEST).unwrap();
        drop(batch);
        // At once: the application may be on its way out.
        assert_eq!(bench.listing(), ["wait.m4a"]);
        assert!(bench.summary().cancelled);
    });
}

#[test]
fn dropping_a_batch_does_not_wait_for_a_writer_that_is_held() {
    with_mpv(|bench| {
        let files = bench.songs(&["stuck"]);
        let (fake, started) = told();
        let batch = bench.start(files, fake, 1);
        started.recv_timeout(LONGEST).unwrap();
        let start = Instant::now();
        drop(batch);
        assert!(start.elapsed() < Duration::from_secs(3));
        // The folders of the test must outlive the writer.
        thread::sleep(Duration::from_secs(5));
    });
}

#[test]
fn an_empty_list_finishes() {
    let mut bench = Bench::new(None);
    let batch = bench.start(Vec::new(), Fake::default(), 1);
    assert_eq!(bench.summary(), Summary::default());
    assert_eq!((batch.progress().total, batch.progress().share), (0, 1.0));
}

#[test]
fn without_libmpv_or_ffmpeg_every_file_fails() {
    let mut bench = Bench::new(None);
    let files = bench.songs(&["a", "b"]);
    let _batch = Batch::start(
        files,
        wav(),
        Destination::Beside,
        bench.tools(),
        Arc::clone(&bench.events),
    );
    let summary = bench.summary();
    assert_eq!(summary.failed.len(), 2);
    assert!(matches!(&summary.failed[0].1, Failure::Tool(why) if why.contains("ffmpeg")));
    let _batch = bench.start(bench.songs(&["a"]), Fake::default(), 1);
    bench.seen.clear();
    let summary = bench.summary();
    assert!(matches!(&summary.failed[0].1, Failure::Tool(why) if why.contains("libmpv")));
    assert_eq!(bench.listing(), ["a.m4a", "b.m4a"]);
}

#[test]
fn a_journal_that_cannot_be_opened_fails_every_file() {
    let mut bench = Bench::new(None);
    let files = bench.songs(&["a", "b"]);
    // The cache folder is a file.
    let tools = Arc::new(Tools {
        ffmpeg: None,
        mpv: None,
        cache_dir: files[0].0.clone(),
    });
    let _batch = Batch::start_with(
        Arc::new(Fake::default()),
        Limits::for_processors(4),
        files,
        wav().into(),
        Destination::Beside,
        tools,
        Arc::clone(&bench.events),
    );
    let failed = bench.summary().failed;
    assert_eq!(failed.len(), 2);
    // The chosen folder has no part in it.
    assert!(
        failed
            .iter()
            .all(|(_, why)| matches!(why, Failure::Tool(_)))
    );
}

/// A video for WebM made with `video`, of which nothing else is kept.
fn into_webm(video: VideoAction) -> VideoPlan {
    VideoPlan {
        format: Format::WebM,
        source: Container::Mp4,
        spherical: false,
        video: Some(video),
        audio: Vec::new(),
        subtitles: Vec::new(),
        data: Vec::new(),
        cover: None,
        more_pictures: Vec::new(),
        unroll: None,
        spares_decoder: false,
        retry: None,
        without_card: None,
    }
}

fn into_av1() -> VideoPlan {
    into_webm(VideoAction::Encode(VideoEncode {
        stream: 0,
        source_codec: VideoCodec::H264,
        encoder: Encoder::SvtAv1,
        threads: None,
        told: None,
        codec: OutVideo::H264,
        ten_bit: false,
        quality: Quality::Small,
        source_bitrate: None,
        pixels_per_second: 640 * 360 * 30,
        width: 640,
        height: 360,
        decoded: (640, 360),
        scale: None,
        rotation: 0,
        deinterlace: Deinterlace::No,
        hdr: Hdr::Sdr,
        colour: Default::default(),
    }))
}

/// The writer of a batch that has `ffmpeg` and no libmpv.
fn writer(ffmpeg: impl Into<PathBuf>) -> Ffmpeg {
    Ffmpeg::new(&Tools {
        ffmpeg: Some(ffmpeg.into()),
        mpv: None,
        cache_dir: std::env::temp_dir(),
    })
}

/// What the bundled `ffmpeg` makes of `plan` and a file of the repository; `None` without it.
fn written(plan: VideoPlan, cancel: bool) -> Option<Result<Vec<Loss>, Unmade>> {
    let ffmpeg = paths::bundled_ffmpeg()?;
    // H.264, a telemetry track and a timecode.
    let source = paths::repo_root().join("core/tests/fixtures/convert/gopro.mov");
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out.tmp");
    let task = Task::Video(Box::new(plan));
    let cancel = AtomicBool::new(cancel);
    Some(writer(ffmpeg).write(&task, &source, &output, &cancel, &|_| {}))
}

#[test]
fn a_sound_may_come_after_much_that_is_not_one() {
    // The rest of a film is read to its end after the last of its sound, and nothing is reported.
    assert_eq!(stall_of_a_sound(0), Duration::from_secs(60));
    assert_eq!(stall_of_a_sound(3_000_000_000), Duration::from_secs(360));
}

/// A writer whose runs all end with `ending`, and the limit each was given.
fn ending_with(ending: Result<(), &'static str>) -> (Ffmpeg, Arc<Mutex<Vec<Duration>>>) {
    let limits = Arc::new(Mutex::new(Vec::new()));
    let given = Arc::clone(&limits);
    let mut ffmpeg = writer("ffmpeg");
    ffmpeg.run = Box::new(move |_, _, _, stall, _, _, _| {
        lock(&given).push(stall);
        ending.map(|()| Ended::default()).map_err(str::to_string)
    });
    (ffmpeg, limits)
}

/// What such a writer makes of `task`, from a source of `bytes`.
fn ran(ffmpeg: &Ffmpeg, task: &Task, bytes: u64) -> Result<Vec<Loss>, Unmade> {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    fs::File::create(&source).unwrap().set_len(bytes).unwrap();
    let cancel = AtomicBool::new(false);
    ffmpeg.write(task, &source, &dir.path().join("out"), &cancel, &|_| {})
}

#[test]
fn a_run_of_a_sound_is_given_the_time_of_its_whole_file() {
    let (ffmpeg, limits) = ending_with(Ok(()));
    ran(&ffmpeg, &Task::Ffmpeg(Vec::new()), 20_000_000).unwrap();
    assert_eq!(*lock(&limits), [Duration::from_secs(62)]);
}

/// A GIF of ten seconds of picture.
fn a_gif() -> Task {
    Task::Gif(Gif {
        stream: 0,
        rotation: 0,
        deinterlace: Deinterlace::No,
        colour: Default::default(),
        tone: None,
        fast: true,
        width: 1920,
        height: 1080,
        longest: None,
        memory: 0,
        length_ms: 10_000,
        choosing_secs: 20,
    })
}

#[test]
fn the_run_of_a_gif_may_stand_still_no_longer_than_any_other() {
    // Each picture read is told of.
    let (ffmpeg, limits) = ending_with(Ok(()));
    ran(&ffmpeg, &a_gif(), 20_000_000).unwrap();
    assert_eq!(*lock(&limits), [STALL]);
}

#[test]
fn once_the_last_picture_is_in_a_gif_is_given_the_time_to_choose_its_colours() {
    let mut ffmpeg = writer("ffmpeg");
    ffmpeg.run = Box::new(|_, _, _, _, _, on_picture, _| {
        assert_eq!(on_picture(0.0), Some(STALL));
        assert_eq!(on_picture(8.9), Some(STALL));
        assert_eq!(on_picture(9.5), Some(STALL + Duration::from_secs(20)));
        Ok(Ended::default())
    });
    ran(&ffmpeg, &a_gif(), 0).unwrap();
}

#[test]
fn the_pictures_read_are_the_first_part_of_the_bar_of_a_gif() {
    let mut ffmpeg = writer("ffmpeg");
    ffmpeg.run = Box::new(|_, _, _, _, _, on_picture, on_time| {
        // The picture starts after its file does.
        assert_eq!(on_picture(2.0), Some(STALL));
        assert_eq!(on_picture(7.0), Some(STALL));
        on_time(4.0);
        Ok(Ended::default())
    });
    let told = Mutex::new(Vec::new());
    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    ffmpeg
        .write(
            &a_gif(),
            &dir.path().join("in"),
            &dir.path().join("out"),
            &cancel,
            &|time| lock(&told).push(time),
        )
        .unwrap();
    assert_eq!(*lock(&told), [0.0, 3.75, 8.5]);
}

#[test]
fn a_picture_past_a_minute_ends_a_gif_without_a_file() {
    let mut ffmpeg = writer("ffmpeg");
    ffmpeg.run = Box::new(|_, _, _, _, _, on_picture, _| {
        assert_eq!(on_picture(2.0), Some(STALL));
        assert!(on_picture(62.0).is_some());
        match on_picture(62.2) {
            Some(_) => Ok(Ended::default()),
            None => Err(ENOUGH.to_string()),
        }
    });
    let failed = Err(Unmade::Failed(Failure::Refused(Refusal::TooLongForGif)));
    assert_eq!(ran(&ffmpeg, &a_gif(), 0), failed);
}

#[test]
fn a_hang_says_whether_the_card_was_decoding() {
    let mut plan = into_av1();
    if let Some(VideoAction::Encode(encode)) = &mut plan.video {
        encode.encoder = Encoder::Hardware(HwEncoder::Amf);
        encode.source_codec = VideoCodec::Hevc;
        (encode.width, encode.height) = (3840, 2160);
        encode.decoded = (3840, 2160);
    }
    let (ffmpeg, _) = ending_with(Err(STALLED));
    for spares in [false, true] {
        plan.spares_decoder = spares;
        let task = Task::Video(Box::new(plan.clone()));
        assert_eq!(
            ran(&ffmpeg, &task, 0),
            Err(Unmade::Hung { decoding: !spares })
        );
    }
}

#[test]
fn a_process_that_does_not_end_is_told_from_one_that_stands_still() {
    let (ffmpeg, _) = ending_with(Err(STUCK));
    let task = Task::Video(Box::new(into_av1()));
    assert_eq!(ran(&ffmpeg, &task, 0), Err(Unmade::Stuck));
}

#[test]
fn what_the_muxer_refuses_is_told_in_the_words_of_ffmpeg() {
    let copy = into_webm(VideoAction::Copy {
        stream: 0,
        codec: VideoCodec::H264,
        dolby_vision: None,
    });
    let mut data = into_av1();
    data.data = vec![1];
    for plan in [copy, data] {
        match written(plan, false) {
            Some(Err(Unmade::Refused(words))) => assert!(!words.starts_with(MUXER), "{words}"),
            None => {}
            other => panic!("{other:?}"),
        }
    }
    assert!(matches!(written(into_av1(), false), None | Some(Ok(_))));
    let cancelled = written(into_av1(), true);
    assert!(matches!(
        cancelled,
        None | Some(Err(Unmade::Failed(Failure::Cancelled)))
    ));
}

#[test]
fn an_encoder_that_cannot_be_opened_is_told_from_the_rest() {
    // NVENC and VideoToolbox are not in one build.
    let nobodys = if cfg!(target_os = "macos") {
        HwEncoder::Nvenc
    } else {
        HwEncoder::VideoToolbox
    };
    assert_eq!(
        unmade(format!("{ENCODER}[h264_nvenc] no")),
        Unmade::Encoder("[h264_nvenc] no".into())
    );
    assert!(matches!(
        unmade(format!("{WORDLESS}exit code: 0xc0000005)")),
        Unmade::Encoder(_)
    ));
    let with = |encoder| {
        let mut plan = into_av1();
        plan.format = Format::Mkv;
        if let Some(VideoAction::Encode(encode)) = &mut plan.video {
            encode.encoder = Encoder::Hardware(encoder);
        }
        written(plan, false)
    };
    // An encoder the build lacks altogether is no such case: nothing was opened.
    assert!(matches!(
        with(nobodys),
        None | Some(Err(Unmade::Failed(Failure::Tool(_))))
    ));
    if let Some(ffmpeg) = paths::bundled_ffmpeg() {
        let case = ProbeCase {
            encoder: nobodys,
            codec: OutVideo::H264,
            ten_bit: false,
        };
        let ffmpeg = writer(ffmpeg);
        let tried = |cancel| ffmpeg.encodes(case, &AtomicBool::new(cancel));
        assert_eq!(tried(false), Ok(false));
        assert_eq!(tried(true), Err(Failure::Cancelled));
        let known = ffmpeg.encoders(&AtomicBool::new(true));
        assert_eq!(known, Err(Failure::Cancelled));
    }
    // This one is in the build, and opens only with a card of NVIDIA.
    if cfg!(windows) {
        let made = with(HwEncoder::Nvenc);
        assert!(
            matches!(made, None | Some(Ok(_) | Err(Unmade::Encoder(_)))),
            "{made:?}"
        );
    }
}

#[test]
fn a_run_that_fails_with_the_cards_decoder_is_made_without_it() {
    let failing = |on_card: bool, error: &str| {
        let mut made = Vec::new();
        let done = without_the_card_if_it_fails(on_card, |on_card| {
            made.push(on_card);
            if on_card {
                Err(error.to_string())
            } else {
                Ok(())
            }
        });
        (made, done)
    };
    assert_eq!(failing(true, "No decoder"), (vec![true, false], Ok(())));
    for error in [CANCELLED, STALLED, DISK_FULL, MUXER, UNREADABLE, ENCODER] {
        assert_eq!(failing(true, error), (vec![true], Err(error.to_string())));
    }
    assert_eq!(failing(false, "No decoder"), (vec![false], Ok(())));
}

#[test]
fn only_a_smaller_file_asked_for_can_fail_to_be_smaller() {
    let choice = |format, quality| Choice {
        format,
        quality,
        size: Default::default(),
    };
    assert!(not_smaller(
        choice(Format::Mp3, Quality::Small),
        Kind::Audio,
        10,
        10
    ));
    assert!(not_smaller(
        choice(Format::Mp3, Quality::Medium),
        Kind::Audio,
        10,
        11
    ));
    assert!(!not_smaller(
        choice(Format::Mp3, Quality::Small),
        Kind::Audio,
        10,
        9
    ));
    assert!(!not_smaller(
        choice(Format::Mp3, Quality::High),
        Kind::Audio,
        10,
        11
    ));
    assert!(!not_smaller(
        choice(Format::Wav, Quality::Small),
        Kind::Audio,
        10,
        11
    ));
    // A GIF is usually larger than the video, whatever was asked.
    assert!(!not_smaller(
        choice(Format::Gif, Quality::Small),
        Kind::Video,
        10,
        11
    ));
}

/// A batch whose thread has not run, and the end it owes.
fn unstarted(bench: &Bench, files: Vec<(PathBuf, Kind)>) -> (Batch, End) {
    Batch::prepare(
        Arc::new(Fake::default()),
        Limits::for_processors(4),
        files,
        wav().into(),
        Destination::Beside,
        bench.tools(),
        Arc::clone(&bench.events),
    )
}

#[test]
fn a_batch_that_never_runs_fails_every_file() {
    let mut bench = Bench::new(None);
    let files = bench.songs(&["a", "b"]);
    let (_batch, end) = unstarted(&bench, files);
    // As when its thread cannot be started.
    drop(end);
    let summary = bench.summary();
    assert_eq!(summary.failed.len(), 2);
    assert!(matches!(summary.failed[0].1, Failure::Tool(_)));
    assert_eq!((summary.left, summary.cancelled), (0, false));
}

#[test]
fn a_waker_that_panics_does_not_break_the_end() {
    let bench = Bench::new(None);
    bench.events.set_waker(|| panic!("the waker panics"));
    let (_batch, end) = unstarted(&bench, Vec::new());
    drop(end);
    assert_eq!(bench.events.take(), [Event::Finished(Summary::default())]);
}

/// Calls `body` with the batch from a thread of the batch, when it next tells of an advance.
fn from_the_waker(body: impl Fn(&mut Option<Batch>) + Send + Sync + 'static) {
    with_mpv(move |mut bench| {
        let files = bench.songs(&["step"]);
        let (fake, started, times, answered) = stepping();
        let batch = Arc::new(Mutex::new(Some(bench.start(files, fake, 1))));
        started.recv_timeout(LONGEST).unwrap();
        // Past the news of the start, so that the step is what wakes.
        thread::sleep(CHANGED_EVERY * 2);
        let (called, calls) = channel();
        let (wake, woken) = channel();
        bench.woken = woken;
        let slot = Arc::clone(&batch);
        bench.events.set_waker(move || {
            if thread::current().name() == Some("convert") {
                body(&mut lock(&slot));
                let _ = called.send(());
            }
            let _ = wake.send(());
        });
        // Only now: news of the start that came later than the sleep has then left the queue as
        // announced, and the step would wake nobody.
        bench.events.take();
        times.send(0.5).unwrap();
        answered.recv_timeout(LONGEST).unwrap();
        calls.recv_timeout(LONGEST).unwrap();
        drop(times);
        bench.seen.clear();
        let summary = bench.summary();
        assert!(summary.cancelled);
        assert_eq!(summary.left, 1);
        assert_eq!(bench.listing(), ["step.m4a"]);
        // The waker, which the batch holds, holds the batch.
        drop(lock(&batch).take());
    });
}

#[test]
fn a_callback_may_read_the_progress_and_cancel() {
    from_the_waker(|batch| {
        if let Some(batch) = batch {
            assert_eq!(batch.progress().total, 1);
            batch.cancel();
        }
    });
}

#[test]
fn a_callback_may_drop_the_batch() {
    from_the_waker(|batch| drop(batch.take()));
}

#[test]
fn many_files_stay_within_the_light_limit() {
    with_mpv(|mut bench| {
        let names: Vec<String> = (0..24).map(|n| format!("s{n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        // One worker of the two of a small computer, and several of a larger one.
        for workers in [1, 3] {
            let files = bench.songs(&names);
            let busy = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
            let fake = Fake {
                busy: Some(Arc::clone(&busy)),
                ..Fake::default()
            };
            bench.seen.clear();
            let _batch = bench.start(files, fake, workers);
            let summary = bench.summary();
            assert_eq!(summary.made.len(), 24);
            assert_eq!(busy.1.load(Ordering::SeqCst), workers);
        }
    });
}

#[test]
fn a_full_disk_lets_the_file_under_way_end() {
    with_mpv(|mut bench| {
        let files = bench.songs(&["step", "full", "a", "b"]);
        let (mut fake, _started, times, _answered) = stepping();
        // The full disk is met while the first file is being written.
        fake.together = Some(Barrier::new(2));
        let batch = bench.start(files, fake, 2);
        let deadline = Instant::now() + LONGEST;
        while batch.progress().done < 1 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(2));
        }
        thread::sleep(Duration::from_millis(100));
        assert_eq!(bench.events.take().last(), Some(&Event::Changed));
        drop(times);
        let summary = bench.summary();
        assert_eq!(summary.made, [bench.path("step.wav")]);
        assert_eq!(
            summary.failed,
            [(bench.path("full.m4a"), Failure::DiskFull)]
        );
        assert_eq!((summary.left, summary.cancelled), (2, false));
        assert_all_counted(&summary, 4);
    });
}

/// The sources `<name>.png`, with one pixel that shows through.
fn pictures(bench: &Bench, names: &[&str]) -> Vec<(PathBuf, Kind)> {
    names
        .iter()
        .map(|name| {
            let path = bench.path(&format!("{name}.png"));
            let mut picture = image::RgbaImage::from_pixel(8, 8, image::Rgba([9, 9, 9, 255]));
            picture.put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));
            picture.save(&path).unwrap();
            (path, Kind::Picture)
        })
        .collect()
}

#[test]
fn pictures_and_songs_share_the_workers() {
    with_mpv(|mut bench| {
        let busy: Arc<(AtomicUsize, AtomicUsize)> = Arc::default();
        let met: Arc<Meeting> = Arc::default();
        let mut files = bench.songs(&["a"]);
        files.extend(pictures(&bench, &["d"]));
        files.extend(bench.songs(&["b", "c"]));
        files.extend(pictures(&bench, &["e", "f"]));
        let fake = Fake {
            busy: Some(Arc::clone(&busy)),
            meet: Some(Arc::clone(&met)),
            ..Fake::default()
        };
        let _batch = bench.start(files, fake, 2);
        let summary = bench.summary();
        assert_eq!(summary.made.len(), 6, "{:?}", summary.failed);
        assert_eq!(busy.1.load(Ordering::SeqCst), 2);
        assert!(lock(&met.0).1, "no song was written beside a picture");
    });
}

#[test]
fn what_reads_the_pictures_is_closed_after_the_last_of_them() {
    with_mpv(|mut bench| {
        // The last picture may be written, fail as it is written or be no picture at all.
        for last in ["d", "fail", "panic", "broken"] {
            let mut files = pictures(&bench, &["c", last]);
            if last == "broken" {
                fs::write(&files[1].0, b"no picture").unwrap();
            }
            files.extend(bench.songs(&["a", "b"]));
            let fake = Fake::default();
            let order = Arc::clone(&fake.order);
            let _batch = bench.start(files, fake, 1);
            bench.summary();
            bench.seen.clear();
            let mut expected = vec!["c.png".to_string(), format!("{last}.png")];
            expected.retain(|name| name != "broken.png");
            expected.extend(["close", "a.m4a", "b.m4a", "close"].map(String::from));
            assert_eq!(*lock(&order), expected);
        }
    });
}

#[test]
fn a_cancel_during_a_batch_of_pictures_leaves_nothing() {
    let mut bench = Bench::new(None);
    let files = pictures(&bench, &["wait", "a", "b"]);
    let sources = bench.listing();
    let (started, seen) = channel();
    let fake = Fake {
        started: Mutex::new(Some(started)),
        ..Fake::default()
    };
    let batch = bench.start(files, fake, 1);
    seen.recv_timeout(LONGEST).unwrap();
    batch.cancel();
    let summary = bench.summary();
    assert!(summary.cancelled);
    assert_eq!((summary.made.len(), summary.left), (0, 3));
    assert_eq!(bench.listing(), sources);
}

#[test]
fn a_picture_changed_since_the_list_read_it_is_read_again() {
    let mut bench = Bench::new(None);
    let path = bench.path("a.jpg");
    image::RgbImage::from_pixel(8, 8, image::Rgb([9, 9, 9]))
        .save(&path)
        .unwrap();
    let stale = Arc::new(picture_facts(&path).unwrap());
    // Now it is a PNG, which to JPG is converted and not skipped.
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(64, 64, image::Rgb([9, 9, 9]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    fs::write(&path, png.into_inner()).unwrap();
    let chosen = Chosen {
        read: HashMap::from([(0, stale)]),
        ..wav().into()
    };
    let _batch = Batch::start_with(
        Arc::new(Fake::default()),
        Limits::for_processors(1),
        vec![(path, Kind::Picture)],
        chosen,
        Destination::Beside,
        bench.tools(),
        Arc::clone(&bench.events),
    );
    let summary = bench.summary();
    assert_eq!((summary.made.len(), summary.skipped), (1, 0), "{summary:?}");
}

/// Saved again over itself, a file can keep its length.
#[test]
fn a_picture_changed_without_changing_length_is_read_again() {
    let mut bench = Bench::new(None);
    let path = bench.path("a.jpg");
    let noise = |x: u32, y: u32| image::Rgb([(x * 37 + y * 91) as u8, (x * y) as u8, y as u8]);
    image::RgbImage::from_fn(64, 64, noise).save(&path).unwrap();
    let stale = Arc::new(picture_facts(&path).unwrap());
    // Now it is a PNG, which to JPG is converted and not skipped.
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([9, 9, 9]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let mut png = png.into_inner();
    assert!((png.len() as u64) < stale.bytes);
    png.resize(stale.bytes as usize, 0);
    let written = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, png).unwrap();
    let file = fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(written + Duration::from_secs(10))
        .unwrap();
    drop(file);
    let chosen = Chosen {
        read: HashMap::from([(0, stale)]),
        ..wav().into()
    };
    let _batch = Batch::start_with(
        Arc::new(Fake::default()),
        Limits::for_processors(1),
        vec![(path, Kind::Picture)],
        chosen,
        Destination::Beside,
        bench.tools(),
        Arc::clone(&bench.events),
    );
    let summary = bench.summary();
    assert_eq!((summary.made.len(), summary.skipped), (1, 0), "{summary:?}");
}

#[test]
fn pictures_that_do_not_fit_in_memory_together_run_one_at_a_time() {
    let busy: Arc<(AtomicUsize, AtomicUsize)> = Arc::default();
    let mut bench = Bench::new(None);
    let files = pictures(&bench, &["a", "b", "c"]);
    let fake = Fake {
        busy: Some(Arc::clone(&busy)),
        ..Fake::default()
    };
    let limits = Limits {
        light: 3,
        memory: 1,
        ..Limits::for_processors(1)
    };
    let _batch = Batch::start_with(
        Arc::new(fake),
        limits,
        files,
        wav().into(),
        Destination::Beside,
        bench.tools(),
        Arc::clone(&bench.events),
    );
    assert_eq!(bench.summary().made.len(), 3);
    assert_eq!(busy.1.load(Ordering::SeqCst), 1);
}

#[test]
fn what_a_picture_lost_is_what_the_writing_found() {
    let mut bench = Bench::new(None);
    // To JPG, which the plan warns will lose the transparency; the writer here finds nothing.
    let files = pictures(&bench, &["clear", "uncovered"]);
    let _batch = bench.start(files, Fake::default(), 1);
    let summary = bench.summary();
    assert_eq!(summary.made.len(), 2, "{:?}", summary.failed);
    assert_eq!(summary.lost, [(bench.path("uncovered.png"), Loss::Cover)]);
}

#[test]
fn limits_without_a_worker_for_pictures_still_give_one() {
    let mut bench = Bench::new(None);
    let files = pictures(&bench, &["a", "b"]);
    let _batch = bench.start(files, Fake::default(), 0);
    assert_eq!(bench.summary().made.len(), 2);
}

#[test]
fn the_memory_of_a_gif_is_counted() {
    let gif = Gif {
        stream: 0,
        rotation: 0,
        deinterlace: Deinterlace::No,
        colour: Default::default(),
        tone: None,
        fast: true,
        width: 3840,
        height: 2160,
        longest: None,
        memory: 900_000_000,
        length_ms: 60_000,
        choosing_secs: 0,
    };
    let work = Work {
        lane: Lane::Processor,
        lost: Vec::new(),
        seconds: Some(60.0),
        whole: None,
        bytes: None,
        task: Task::Gif(gif),
    };
    let need = need_of(&work);
    assert_eq!(need.memory, Some(900_000_000));
    assert!(need.above_1080p);
}

#[test]
fn a_chosen_folder_that_disappears_is_not_taken_for_a_missing_original() {
    with_mpv(|mut bench| {
        for (name, lost) in [
            ("eject", Failure::CannotWrite),
            ("unplug", Failure::CannotWrite),
            ("both", Failure::Missing),
        ] {
            let files = bench.songs(&["first", name, "later"]);
            let out = bench.path(name);
            fs::create_dir(&out).unwrap();
            let dest = Destination::Folder(out);
            bench.seen.clear();
            let _batch = bench.start_to(files, Fake::default(), 1, dest);
            let summary = bench.summary();
            assert_eq!(summary.made.len(), 1, "{name}: {summary:?}");
            assert_eq!(
                summary.failed,
                [
                    (bench.path(&format!("{name}.m4a")), lost),
                    (bench.path("later.m4a"), Failure::CannotWrite),
                ],
                "{name}"
            );
            assert!(summary.folder_gone, "{name}");
        }
    });
}

#[test]
fn svt_av1_makes_one_video_at_a_time_while_a_film_plays() {
    let VideoAction::Encode(encode) = into_av1().video.unwrap() else {
        panic!("not encoded");
    };
    let plan = into_webm(VideoAction::Encode(VideoEncode {
        threads: Some(Threads {
            level: None,
            memory: 1 << 30,
        }),
        ..encode
    }));
    let work = Work {
        lane: Lane::Processor,
        lost: Vec::new(),
        seconds: None,
        whole: None,
        bytes: None,
        task: Task::Video(Box::new(plan)),
    };
    let need = need_of(&work);
    assert_eq!(need.av1, 1 << 30);
    let limits = Limits {
        av1_memory: 2 << 30,
        ..Limits::for_processors(12)
    };
    for (playing, second) in [(false, Some(0)), (true, None)] {
        let queue = Queue {
            playing,
            ..Queue::default()
        };
        let found = lanes::next(&[need], &[need], &queue.limits(&limits));
        assert_eq!(found, second, "{playing}");
    }
}

#[test]
fn an_output_that_stops_short_of_its_source_is_damaged() {
    assert!(ends_early(2.0, 1.16));
    assert!(ends_early(3600.0, 3598.0));
    assert!(!ends_early(2.0, 2.0));
    assert!(!ends_early(2.0, 2.3));
    assert!(!ends_early(200.0, 199.6));
    assert!(!ends_early(200.0, 0.0));
}

/// Silence in mono at 8 kHz.
fn one_second_of_aiff() -> Vec<u8> {
    let data = 16_000u32;
    let mut aiff = b"FORM".to_vec();
    aiff.extend((46 + data).to_be_bytes());
    aiff.extend(b"AIFFCOMM");
    aiff.extend(18u32.to_be_bytes());
    aiff.extend([0, 1]);
    aiff.extend(8000u32.to_be_bytes());
    aiff.extend([0, 16]);
    // The rate, as a float of 80 bits.
    aiff.extend([0x40, 0x0B, 0xFA, 0, 0, 0, 0, 0, 0, 0]);
    aiff.extend(b"SSND");
    aiff.extend((8 + data).to_be_bytes());
    aiff.resize(aiff.len() + 8 + data as usize, 0);
    aiff
}

#[test]
fn damage_is_told_once_and_only_where_the_length_is_trusted() {
    with_mpv(|mut bench| {
        let mut files = bench.songs(&["undecoded", "tagged"]);
        // A length that may be made up from the bit rate.
        let mp3 = bench.path("undecoded.mp3");
        let (_, unsure) = UNSURE[2];
        fs::write(&mp3, unsure).unwrap();
        files.push((mp3, Kind::Audio));
        // The chapters of an MP4 may go on past its sound, so this one has none.
        let short = bench.path("short.aiff");
        fs::write(&short, one_second_of_aiff()).unwrap();
        files.insert(0, (short, Kind::Audio));
        let _batch = bench.start(files, Fake::default(), 1);
        let lost = bench.summary().lost;
        let damaged: Vec<_> = lost.iter().filter(|l| l.1 == Loss::Damaged).collect();
        assert_eq!(
            damaged,
            [
                &(bench.path("short.aiff"), Loss::Damaged),
                &(bench.path("undecoded.m4a"), Loss::Damaged)
            ]
        );
    });
}

#[test]
fn only_a_file_that_becomes_sound_is_asked_about_its_track() {
    with_mpv(|bench| {
        let song = bench.path("a.m4a");
        fs::write(&song, SONG).unwrap();
        let mpv = bench.tools().mpv.clone().unwrap();
        let cancel = AtomicBool::new(false);
        let mut facts = Reader::new(&mpv).unwrap().media(&song, &cancel).unwrap();
        // A second track: the file is one to ask about.
        facts.media.audio.push(facts.media.audio[0].clone());
        facts.audio.push(facts.audio[0].clone());
        // A question that is asked ends at once, cancelled.
        let tools = Arc::new(Tools {
            ffmpeg: Some(PathBuf::from("ffmpeg")),
            mpv: None,
            cache_dir: bench.cache.path().to_path_buf(),
        });
        let (batch, _end) = Batch::prepare(
            Arc::new(Fake::default()),
            Limits::for_processors(1),
            vec![(song.clone(), Kind::Audio)],
            wav().into(),
            Destination::Beside,
            tools,
            Arc::clone(&bench.events),
        );
        batch.shared.cancel.store(true, Ordering::SeqCst);
        let caps = Capabilities::from_lists("", "");
        for (format, asked) in [
            (Format::Flac, true),
            (Format::Mp4, false),
            (Format::Gif, false),
        ] {
            let said = batch
                .shared
                .ask_about_the_track(&song, format, None, &caps, &mut facts);
            assert_eq!(said == Err(Failure::Cancelled), asked, "{format:?}");
        }
    });
}

/// Long enough for a worker that is free to take a file.
const QUIET: Duration = Duration::from_millis(300);

/// A batch of `videos` videos and then `songs` songs, with four workers and memory for the reading
/// of two videos at once, whose reads wait at the gate that is returned.
fn held_reads(bench: &Bench, videos: usize, songs: usize) -> (Batch, Receiver<usize>, Sender<()>) {
    let mut files: Vec<_> = (0..videos)
        .map(|n| {
            let path = bench.path(&format!("v{n}.mp4"));
            fs::write(&path, SONG).unwrap();
            (path, Kind::Video)
        })
        .collect();
    let names: Vec<String> = (0..songs).map(|n| format!("s{n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    files.extend(bench.songs(&names));
    let (told, reads) = channel();
    let (through, gate) = channel();
    let fake = Fake {
        held_reads: Some((told, Mutex::new(gate))),
        ..Fake::default()
    };
    let limits = Limits {
        light: 4,
        memory: 400 << 20,
        ..Limits::for_processors(1)
    };
    let batch = Batch::start_with(
        Arc::new(fake),
        limits,
        files,
        wav().into(),
        Destination::Beside,
        bench.tools(),
        Arc::clone(&bench.events),
    );
    (batch, reads, through)
}

/// The files whose reading begins now, in list order.
fn begun(reads: &Receiver<usize>, count: usize) -> Vec<usize> {
    let mut begun: Vec<usize> = (0..count)
        .map(|_| reads.recv_timeout(LONGEST).unwrap())
        .collect();
    assert!(reads.recv_timeout(QUIET).is_err(), "more than {count}");
    begun.sort_unstable();
    begun
}

#[test]
fn videos_are_read_no_further_than_the_memory_goes() {
    let mut bench = Bench::new(None);
    let (_batch, reads, through) = held_reads(&bench, 6, 0);
    assert_eq!(begun(&reads, 2), [0, 1]);
    for next in 2..6 {
        through.send(()).unwrap();
        assert_eq!(begun(&reads, 1), [next]);
    }
    drop(through);
    assert_eq!(bench.summary().failed.len(), 6);
}

#[test]
fn a_song_behind_videos_is_read_before_them() {
    let mut bench = Bench::new(None);
    let (_batch, reads, through) = held_reads(&bench, 4, 1);
    assert_eq!(begun(&reads, 3), [0, 1, 4]);
    drop(through);
    assert_eq!(bench.summary().failed.len(), 5);
}

#[test]
fn a_cancel_ends_a_batch_whose_workers_wait_to_read() {
    let mut bench = Bench::new(None);
    let (batch, reads, through) = held_reads(&bench, 6, 0);
    assert_eq!(begun(&reads, 2), [0, 1]);
    batch.cancel();
    drop(through);
    let summary = bench.summary();
    assert!(summary.cancelled);
    assert_eq!(summary.left + summary.failed.len(), 6);
    assert!(summary.left >= 4, "{summary:?}");
    assert!(reads.try_recv().is_err());
}
