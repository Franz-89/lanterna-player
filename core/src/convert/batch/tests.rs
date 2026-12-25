use std::fs;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Barrier, Mutex};
use std::time::Instant;

use super::*;
use crate::cast::media::{Container, Hdr, VideoCodec};
use crate::convert::paths;
use crate::convert::video::quality::Encoder;
use crate::convert::video::{Retry, VideoAction, VideoEncode};
use crate::convert::{Format, Refusal, libmpv};
use crate::media::encoders::OutVideo;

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
/// source is removed under it), `removed` (the same, and it says it has made the file), `panic`, `wait`
/// (writes a part, then waits for a cancel), `late` (waits for a cancel, then says it has made the
/// file), `stuck` (does not heed a cancel), `step` (reports the times it is sent); any other is made.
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
}

impl Writer for Fake {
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
    ) -> Result<Vec<Loss>, Failure> {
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
        let wait_for_cancel = || {
            let deadline = Instant::now() + LONGEST;
            while !cancel.load(Ordering::SeqCst) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(2));
            }
        };
        fs::write(output, b"part").unwrap();
        match source.file_stem().unwrap().to_str().unwrap() {
            "fail" => return Err(Failure::Tool("broken".into())),
            "full" => return Err(Failure::DiskFull),
            "vanish" => {
                fs::remove_file(source).unwrap();
                return Err(Failure::Tool("cannot open the input".into()));
            }
            "panic" => panic!("the writer panics"),
            "wait" | "wait2" => {
                on_time(0.5);
                wait_for_cancel();
                return Err(Failure::Cancelled);
            }
            "removed" => fs::remove_file(source).unwrap(),
            "late" => wait_for_cancel(),
            "stuck" => thread::sleep(Duration::from_secs(5)),
            "step" => {
                let (times, told) = lock(&self.steps).take().unwrap();
                for time in times {
                    on_time(time);
                    let _ = told.send(());
                }
            }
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

    fn free_space(&self, _: &Path) -> Option<u64> {
        self.room
    }
}

/// A folder of sources, a cache folder and the queue of one batch.
struct Bench {
    dir: tempfile::TempDir,
    cache: tempfile::TempDir,
    events: Arc<EventQueue<Event>>,
    woken: Receiver<()>,
    seen: Vec<Event>,
    mpv: Option<Arc<MpvLib>>,
}

impl Bench {
    fn new(mpv: Option<Arc<MpvLib>>) -> Bench {
        let events = EventQueue::new();
        let (wake, woken) = channel();
        events.set_waker(move || {
            let _ = wake.send(());
        });
        Bench {
            dir: tempfile::tempdir().unwrap(),
            cache: tempfile::tempdir().unwrap(),
            events,
            woken,
            seen: Vec::new(),
            mpv,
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
        Arc::new(Tools {
            ffmpeg: None,
            mpv: self.mpv.clone(),
            cache_dir: self.cache.path().to_path_buf(),
        })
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
    let mut tools = bench.tools();
    Arc::get_mut(&mut tools).unwrap().cache_dir = files[0].0.clone();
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
    assert!(failed.iter().all(|(_, why)| *why == Failure::CannotWrite));
}

#[test]
fn the_stall_limit_grows_with_the_source() {
    assert_eq!(stall_limit(0), Duration::from_secs(60));
    assert_eq!(stall_limit(3_000_000_000), Duration::from_secs(360));
}

#[test]
fn the_index_moved_to_the_front_is_allowed_for() {
    let size = 5_000_000_000;
    let mkv = video_stall_limit(Format::Mkv, size);
    assert_eq!(mkv, stall_limit(size));
    assert_eq!(video_stall_limit(Format::WebM, size), mkv);
    // The whole file read and written again at the end, at 10 MB a second each way.
    assert!(video_stall_limit(Format::Mp4, size) >= Duration::from_secs(1500));
    assert!(video_stall_limit(Format::Mov, size) >= Duration::from_secs(1500));
}

/// A plan that copies H.264 into WebM, which its muxer refuses, and falls back on AV1.
fn refused_copy() -> VideoPlan {
    let plan = |video| VideoPlan {
        format: Format::WebM,
        source: Container::Mp4,
        spherical: false,
        video: Some(video),
        audio: Vec::new(),
        subtitles: Vec::new(),
        data: Vec::new(),
        cover: None,
        more_pictures: Vec::new(),
        retry: None,
    };
    let encoded = plan(VideoAction::Encode(VideoEncode {
        stream: 0,
        source_codec: VideoCodec::H264,
        encoder: Encoder::SvtAv1,
        codec: OutVideo::H264,
        ten_bit: false,
        quality: Quality::Small,
        source_bitrate: None,
        pixels_per_second: 640 * 360 * 30,
        width: 640,
        height: 360,
        rotation: 0,
        deinterlace: false,
        hdr: Hdr::Sdr,
        colour: Default::default(),
    }));
    let mut copy = plan(VideoAction::Copy {
        stream: 0,
        codec: VideoCodec::H264,
        dolby_vision: None,
    });
    copy.retry = Some(Box::new(Retry {
        plan: encoded,
        lost: vec![Loss::Tags],
    }));
    copy
}

#[test]
fn a_refused_copy_is_tried_again_by_encoding() {
    let ffmpeg = paths::repo_root().join("vendor/libmpv/ffmpeg.exe");
    let sample = paths::sample("h264-1080p.mp4", false);
    if !ffmpeg.is_file() || !sample.is_file() {
        eprintln!("SKIPPED: the bundled ffmpeg or the sample is missing");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("short.mp4");
    let made = std::process::Command::new(&ffmpeg)
        .args(["-nostdin", "-v", "error", "-t", "1", "-i"])
        .arg(&sample)
        .args(["-c", "copy"])
        .arg(&source)
        .status()
        .unwrap();
    assert!(made.success());
    let output = dir.path().join("out.tmp");
    let writer = Ffmpeg::new(Some(ffmpeg));
    let write = |plan: VideoPlan, cancel: bool| {
        let task = Task::Video(Box::new(plan));
        let cancel = AtomicBool::new(cancel);
        writer.write(&task, &source, &output, &cancel, &|_| {})
    };
    assert_eq!(write(refused_copy(), false), Ok(vec![Loss::Tags]));
    assert!(fs::metadata(&output).unwrap().len() > 0);
    // Without a second way it fails, in the words of ffmpeg.
    let mut alone = refused_copy();
    alone.retry = None;
    match write(alone, false) {
        Err(Failure::Tool(words)) => assert!(!words.starts_with(MUXER), "{words}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(write(refused_copy(), true), Err(Failure::Cancelled));
}

#[test]
fn a_refused_data_track_is_left_out_by_the_second_try() {
    let ffmpeg = paths::repo_root().join("vendor/libmpv/ffmpeg.exe");
    if !ffmpeg.is_file() {
        eprintln!("SKIPPED: the bundled ffmpeg is missing");
        return;
    }
    let source = paths::repo_root().join("core/tests/fixtures/convert/gopro.mov");
    // Encoded already, with the timecode mapped, which the muxer of MP4 refuses.
    let mut plan = *refused_copy().retry.unwrap();
    plan.plan.format = Format::Mp4;
    let mut refused = plan.plan.clone();
    refused.data = vec![2];
    refused.retry = Some(Box::new(Retry {
        plan: plan.plan,
        lost: vec![Loss::Data],
    }));
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out.tmp");
    let task = Task::Video(Box::new(refused));
    let cancel = AtomicBool::new(false);
    let written = Ffmpeg::new(Some(ffmpeg)).write(&task, &source, &output, &cancel, &|_| {});
    assert_eq!(written, Ok(vec![Loss::Data]));
}

#[test]
fn a_try_refused_too_is_followed_by_the_next() {
    let ffmpeg = paths::repo_root().join("vendor/libmpv/ffmpeg.exe");
    if !ffmpeg.is_file() {
        eprintln!("SKIPPED: the bundled ffmpeg is missing");
        return;
    }
    let source = paths::repo_root().join("core/tests/fixtures/convert/gopro.mov");
    // A copy that the muxer of WebM refuses, then AV1 with a data track, which it refuses too.
    let mut plan = refused_copy();
    let encoded = &mut plan.retry.as_mut().unwrap().plan;
    let without = encoded.clone();
    encoded.data = vec![1];
    encoded.retry = Some(Box::new(Retry {
        plan: without,
        lost: vec![Loss::Data],
    }));
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out.tmp");
    let task = Task::Video(Box::new(plan));
    let cancel = AtomicBool::new(false);
    let written = Ffmpeg::new(Some(ffmpeg)).write(&task, &source, &output, &cancel, &|_| {});
    assert_eq!(written, Ok(vec![Loss::Tags, Loss::Data]));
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
    for error in [CANCELLED, STALLED, DISK_FULL, MUXER, UNREADABLE] {
        assert_eq!(failing(true, error), (vec![true], Err(error.to_string())));
    }
    assert_eq!(failing(false, "No decoder"), (vec![false], Ok(())));
}

#[test]
fn only_a_smaller_file_asked_for_can_fail_to_be_smaller() {
    let choice = |format, quality| Choice { format, quality };
    assert!(not_smaller(choice(Format::Mp3, Quality::Small), 10, 10));
    assert!(not_smaller(choice(Format::Mp3, Quality::Medium), 10, 11));
    assert!(!not_smaller(choice(Format::Mp3, Quality::Small), 10, 9));
    assert!(!not_smaller(choice(Format::Mp3, Quality::High), 10, 11));
    assert!(!not_smaller(choice(Format::Wav, Quality::Small), 10, 11));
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
        bench.events.take();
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
        times.send(0.5).unwrap();
        answered.recv_timeout(LONGEST).unwrap();
        calls.recv_timeout(LONGEST).unwrap();
        drop(times);
        bench.seen.clear();
        let summary = bench.summary();
        assert!(summary.cancelled);
        assert_eq!(summary.left, 1);
        assert_eq!(bench.listing(), ["step.m4a"]);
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
