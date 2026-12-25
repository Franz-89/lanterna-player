//! Videos on the graphics card: how many at once, and what happens when its encoder fails.

use super::*;
use crate::media::encoders::HwSupport;

/// One second of H.264 in AVI, which is never copied.
const FILM: &[u8] = include_bytes!("../../../../tests/fixtures/convert/h264-bframes.avi");
/// One of MPEG-4, which Matroska takes as it is.
const COPIED: &[u8] = include_bytes!("../../../../tests/fixtures/convert/mpeg4-bframes.avi");

/// How a file is being made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Copy,
    Card,
    Processor,
}

/// A write the script answers.
struct Call<'a> {
    name: &'a str,
    way: Way,
    /// How many are running on the card, this one included.
    together: usize,
    on_time: &'a dyn Fn(f64),
}

type Script = dyn Fn(&Lab, Call) -> Result<(), Unmade> + Send + Sync;

/// A computer with a card, whose writer does what `script` says.
struct Lab {
    encoders: EncoderCaps,
    script: Box<Script>,
    on_card: AtomicUsize,
    /// Every write, in the order they started, with how many there were on the card.
    calls: Mutex<Vec<(String, Way, usize)>>,
}

impl Lab {
    fn new(script: impl Fn(&Lab, Call) -> Result<(), Unmade> + Send + Sync + 'static) -> Arc<Lab> {
        Arc::new(Lab {
            encoders: EncoderCaps::new(HwSupport::FULL, HwSupport::NONE, HwSupport::NONE),
            script: Box::new(script),
            on_card: AtomicUsize::new(0),
            calls: Mutex::default(),
        })
    }

    fn wait(&self, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "{:?}", lock(&self.calls));
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// Waits until `count` writes have started.
    fn started(&self, count: usize) {
        self.wait(|| lock(&self.calls).len() >= count);
    }

    /// Waits until a second one has started on the card and ended there, and the batch knows.
    fn outlast_the_second(&self) {
        self.started(2);
        self.wait(|| self.on_card.load(Ordering::SeqCst) == 1);
        thread::sleep(Duration::from_millis(50));
    }

    fn ways_of(&self, name: &str) -> Vec<Way> {
        let calls = lock(&self.calls);
        let of_it = calls.iter().filter(|call| call.0 == name);
        of_it.map(|call| call.1).collect()
    }

    /// How many were on the card as each write on it started.
    fn on_the_card(&self) -> Vec<usize> {
        let calls = lock(&self.calls);
        let of_it = calls.iter().filter(|call| call.1 == Way::Card);
        of_it.map(|call| call.2).collect()
    }
}

impl Writer for Lab {
    fn capabilities(&self) -> Result<Capabilities, Failure> {
        Ok(Capabilities::from_lists(
            " V....D libsvtav1 x\n A....D aac x\n",
            "  E  mp4 x\n  E  mov x\n  E  matroska x\n",
        ))
    }

    fn encoders(&self) -> EncoderCaps {
        self.encoders
    }

    fn write(
        &self,
        task: &Task,
        source: &Path,
        output: &Path,
        _cancel: &AtomicBool,
        on_time: &(dyn Fn(f64) + Sync),
    ) -> Result<Vec<Loss>, Unmade> {
        let Task::Video(plan) = task else {
            panic!("not a video");
        };
        let way = match plan.encoded().map(|encode| encode.encoder) {
            None => Way::Copy,
            Some(Encoder::Hardware(_)) => Way::Card,
            Some(Encoder::SvtAv1) => Way::Processor,
        };
        let one = usize::from(way == Way::Card);
        let name = source.file_stem().unwrap().to_str().unwrap();
        let together = {
            let mut calls = lock(&self.calls);
            let together = self.on_card.fetch_add(one, Ordering::SeqCst) + one;
            calls.push((name.to_string(), way, together));
            together
        };
        let call = Call {
            name,
            way,
            together,
            on_time,
        };
        let done = (self.script)(self, call);
        self.on_card.fetch_sub(one, Ordering::SeqCst);
        done?;
        fs::write(output, b"made").unwrap();
        Ok(Vec::new())
    }
}

fn refuses() -> Result<(), Unmade> {
    Err(Unmade::Encoder("no session".into()))
}

fn films(bench: &Bench, names: &[&str], bytes: &[u8]) -> Vec<(PathBuf, Kind)> {
    names
        .iter()
        .map(|name| {
            let path = bench.path(&format!("{name}.avi"));
            fs::write(&path, bytes).unwrap();
            (path, Kind::Video)
        })
        .collect()
}

fn into(format: Format) -> Chosen {
    let video = Choice {
        format,
        quality: Quality::High,
    };
    Choices {
        video,
        ..Choices::default()
    }
    .into()
}

fn start(bench: &Bench, lab: &Arc<Lab>, files: Vec<(PathBuf, Kind)>, chosen: Chosen) -> Batch {
    Batch::start_with(
        Arc::clone(lab) as Arc<dyn Writer>,
        Limits::for_processors(12),
        files,
        chosen,
        Destination::Beside,
        bench.tools(),
        Arc::clone(&bench.events),
    )
}

#[test]
fn a_refused_session_is_tried_again_alone() {
    with_mpv(|mut bench| {
        let lab = Lab::new(|lab, call| {
            if call.together > 1 {
                return refuses();
            }
            // The first goes on until the second has been refused.
            let first = lock(&lab.calls)[0].0 == call.name;
            if first {
                lab.outlast_the_second();
            }
            Ok(())
        });
        let files = films(&bench, &["a", "b", "c", "d"], FILM);
        let _batch = start(&bench, &lab, files, into(Format::Mp4));
        let summary = bench.summary();
        assert_eq!(summary.made.len(), 4, "{summary:?}");
        assert_eq!(summary.without_card, 0);
        // One was refused, and from then on each had the card for itself.
        assert_eq!(lab.on_the_card(), [1, 2, 1, 1, 1]);
        let calls = lock(&lab.calls);
        assert_eq!(calls[1].0, calls[2].0, "the refused one is the next");
    });
}

#[test]
fn the_one_that_was_there_first_is_tried_again_too() {
    with_mpv(|mut bench| {
        // The memory of the card runs out for the first, once the second has started.
        let lab = Lab::new(|lab, call| {
            lab.started(2);
            match lab.ways_of(call.name).len() {
                1 if call.together == 1 => refuses(),
                _ => Ok(()),
            }
        });
        let files = films(&bench, &["a", "b"], FILM);
        let _batch = start(&bench, &lab, files, into(Format::Mp4));
        let summary = bench.summary();
        assert_eq!((summary.made.len(), summary.without_card), (2, 0));
        assert_eq!(lab.on_the_card(), [1, 2, 1]);
    });
}

#[test]
fn a_broken_encoder_falls_back() {
    with_mpv(|mut bench| {
        for format in [Format::Mp4, Format::Mkv] {
            let lab = Lab::new(|_, call| match call.way {
                Way::Card => refuses(),
                _ => Ok(()),
            });
            let files = films(&bench, &["a", "b", "c"], FILM);
            bench.seen.clear();
            let _batch = start(&bench, &lab, files, into(format));
            let summary = bench.summary();
            assert_eq!((summary.made.len(), summary.without_card), (3, 3));
            assert_eq!(summary.failed, []);
            for name in ["a", "b", "c"] {
                let ways = lab.ways_of(name);
                assert_eq!(ways.last(), Some(&Way::Processor), "{name}: {ways:?}");
                assert!(ways.len() <= 3, "{name}: {ways:?}");
            }
        }
    });
}

#[test]
fn mov_without_an_encoder_fails_with_its_reason() {
    with_mpv(|mut bench| {
        let lab = Lab::new(|_, _| refuses());
        let files = films(&bench, &["a"], FILM);
        let source = files[0].0.clone();
        let _batch = start(&bench, &lab, files, into(Format::Mov));
        assert_eq!(
            bench.summary().failed,
            [(source, Failure::Refused(Refusal::NeedsHardware))]
        );
        assert_eq!(lab.ways_of("a"), [Way::Card]);
        assert_eq!(bench.listing(), ["a.avi"]);
    });
}

#[test]
fn a_file_that_fails_for_itself_is_not_tried_again() {
    with_mpv(|mut bench| {
        let lab = Lab::new(|_, _| Err(Failure::Tool("broken".into()).into()));
        let files = films(&bench, &["a"], FILM);
        let source = files[0].0.clone();
        let _batch = start(&bench, &lab, files, into(Format::Mp4));
        let failed = bench.summary().failed;
        assert_eq!(failed, [(source, Failure::Tool("broken".into()))]);
        assert_eq!(lab.ways_of("a"), [Way::Card]);
    });
}

#[test]
fn an_encoder_that_hangs_is_not_used_again() {
    with_mpv(|mut bench| {
        for (format, made) in [(Format::Mp4, 3), (Format::Mov, 0)] {
            let lab = Lab::new(|_, call| match call.way {
                Way::Card => Err(Failure::Stalled.into()),
                _ => Ok(()),
            });
            let files = films(&bench, &["a", "b", "c"], FILM);
            let mut chosen = into(format);
            // One at a time, so that the others wait while it hangs.
            chosen.playing = true;
            bench.seen.clear();
            let batch = start(&bench, &lab, files, chosen);
            let summary = bench.summary();
            assert_eq!(lab.on_the_card(), [1], "{format:?}");
            assert_eq!((summary.made.len(), summary.without_card), (made, made));
            assert_eq!(summary.failed.len(), 3 - made);
            let no_card = Failure::Refused(Refusal::NeedsHardware);
            assert!(summary.failed.iter().all(|(_, why)| *why == no_card));
            assert_eq!(batch.progress().done, 3);
        }
    });
}

#[test]
fn playback_leaves_room_on_the_card() {
    with_mpv(|mut bench| {
        let lab = Lab::new(|_, _| {
            thread::sleep(Duration::from_millis(200));
            Ok(())
        });
        let files = films(&bench, &["a", "b", "c", "d"], FILM);
        let mut chosen = into(Format::Mp4);
        chosen.playing = true;
        let batch = start(&bench, &lab, files, chosen);
        lab.started(2);
        batch.set_playing(false);
        assert_eq!(bench.summary().made.len(), 4);
        let most = lab.on_the_card();
        assert_eq!(most[..2], [1, 1]);
        assert!(most[2..].contains(&2), "{most:?}");
    });
}

#[test]
fn a_refused_copy_is_encoded_on_the_card_in_its_turn() {
    with_mpv(|mut bench| {
        let lab = Lab::new(|lab, call| match call.way {
            Way::Copy => {
                // Copies come first, and one at a time.
                assert_eq!(lab.on_card.load(Ordering::SeqCst), 0);
                (call.on_time)(0.5);
                Err(Unmade::Refused("no such tag".into()))
            }
            _ => Ok(()),
        });
        let files = films(&bench, &["a", "b"], COPIED);
        let batch = start(&bench, &lab, files, into(Format::Mkv));
        let mut share = 0.0;
        while share < 1.0 {
            let now = batch.progress().share;
            assert!(now >= share, "{share} then {now}");
            share = now;
        }
        let summary = bench.summary();
        assert_eq!((summary.made.len(), summary.without_card), (2, 0));
        let ways: Vec<Way> = lock(&lab.calls).iter().map(|call| call.1).collect();
        assert_eq!(ways, [Way::Copy, Way::Copy, Way::Card, Way::Card]);
    });
}

#[test]
fn a_refused_copy_goes_to_the_processor_where_there_is_no_card() {
    with_mpv(|mut bench| {
        let mut lab = Lab::new(|_, call| match call.way {
            Way::Copy => Err(Unmade::Refused("no such tag".into())),
            _ => Ok(()),
        });
        Arc::get_mut(&mut lab).unwrap().encoders = EncoderCaps::default();
        let files = films(&bench, &["a"], COPIED);
        let _batch = start(&bench, &lab, files, into(Format::Mkv));
        assert_eq!(bench.summary().without_card, 1);
        assert_eq!(lab.ways_of("a"), [Way::Copy, Way::Processor]);
    });
}

#[test]
fn a_file_is_made_a_few_times_at_most() {
    with_mpv(|mut bench| {
        // Everything that can go wrong does.
        let lab = Lab::new(|_, call| match call.way {
            Way::Card => {
                thread::sleep(Duration::from_millis(30));
                refuses()
            }
            _ => Err(Unmade::Refused("no such tag".into())),
        });
        let names = ["a", "b", "c", "d"];
        let files = films(&bench, &names, COPIED);
        let _batch = start(&bench, &lab, files, into(Format::Mkv));
        let summary = bench.summary();
        assert_eq!(summary.made, [] as [PathBuf; 0]);
        let words = Failure::Tool("no such tag".into());
        assert!(summary.failed.iter().all(|(_, why)| *why == words));
        for name in names {
            let ways = lab.ways_of(name);
            assert!((3..=MOST_TURNS).contains(&ways.len()), "{ways:?}");
        }
        assert_eq!(bench.listing().len(), names.len());
    });
}

#[test]
fn a_cancel_leaves_what_waits_for_another_try() {
    with_mpv(|mut bench| {
        let (send, receive) = channel();
        let lab = Lab::new(move |lab, call| {
            if call.together == 2 {
                return refuses();
            }
            lab.outlast_the_second();
            send.send(()).unwrap();
            thread::sleep(Duration::from_millis(200));
            Err(Failure::Cancelled.into())
        });
        let files = films(&bench, &["a", "b"], FILM);
        let batch = start(&bench, &lab, files, into(Format::Mp4));
        receive.recv_timeout(LONGEST).unwrap();
        batch.cancel();
        let summary = bench.summary();
        assert!(summary.cancelled);
        assert_eq!((summary.left, lock(&lab.calls).len()), (2, 2));
        assert_eq!(bench.listing(), ["a.avi", "b.avi"]);
    });
}
