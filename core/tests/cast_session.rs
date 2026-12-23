//! The cast mode with its real workers against the fake renderer of `common`: what the TV is told, and in which
//! order, when the user is quick.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lanterna_core::cast::discovery::{CastDevice, describe_device};
use lanterna_core::cast::http::LanHttp;
use lanterna_core::cast::machine::Phase;
use lanterna_core::cast::session::{
    Cast, CastEvent, Failure, Here, Input, Left, Local, LocalPlayer, Message, Outcome, Request,
    Resume, STOP_WAIT,
};
use lanterna_core::cast::{CastMedia, CastPrefs, Container, Hdr, VideoCodec, VideoStream};

mod common;
use common::*;

const SINK: &str = "http-get:*:video/mp4:*,http-get:*:audio/mp4:*";
const PATIENCE: Duration = Duration::from_secs(20);

/// A player that only remembers what it is told of the TV.
struct Waiting {
    load: Mutex<Instant>,
    container: Mutex<Container>,
    elsewhere: Mutex<Option<(Instant, f64)>>,
    /// Where the file was sent when a cast ended.
    moved: Mutex<Option<(Instant, f64)>>,
    /// The position when it was written to disk.
    saved: Mutex<Option<f64>>,
    waiting: AtomicBool,
    /// A hand-over is under way, and its file has loaded.
    hand_over: AtomicBool,
    handed_over: AtomicBool,
    /// The load that was seen to its end on the TV.
    ended: Mutex<Option<Instant>>,
}

impl Waiting {
    fn elsewhere(&self) -> Option<f64> {
        self.elsewhere.lock().unwrap().map(|(_, secs)| secs)
    }
}

impl LocalPlayer for Waiting {
    fn cast_media(&self) -> lanterna_core::Result<CastMedia> {
        Ok(CastMedia {
            container: self.container.lock().unwrap().clone(),
            duration: Some(180.0),
            video: Some(VideoStream {
                ff_index: Some(0),
                codec: VideoCodec::H264,
                profile: None,
                bit_depth: 8,
                width: 1280,
                height: 720,
                fps: Some(30.0),
                hdr: Hdr::Sdr,
            }),
            audio: Vec::new(),
            subtitles: Vec::new(),
        })
    }
    fn loaded_at(&self) -> Option<Instant> {
        Some(*self.load.lock().unwrap())
    }
    fn set_position_elsewhere(&self, loaded_at: Instant, secs: f64) {
        if self.loaded_at() == Some(loaded_at) {
            *self.elsewhere.lock().unwrap() = Some((loaded_at, secs));
        }
    }
    fn move_from_elsewhere(&self, loaded_at: Instant, secs: f64) {
        *self.moved.lock().unwrap() = Some((loaded_at, secs));
    }
    fn set_waiting(&self, waiting: bool) {
        self.waiting.store(waiting, Ordering::SeqCst);
    }
    fn ended_elsewhere(&self, loaded_at: Instant) {
        *self.ended.lock().unwrap() = Some(loaded_at);
    }
    fn hand_over_next(&self) {
        self.hand_over.store(true, Ordering::SeqCst);
    }
    fn is_handed_over(&self) -> bool {
        self.handed_over.load(Ordering::SeqCst)
    }
    fn end_hand_over(&self) {
        self.hand_over.store(false, Ordering::SeqCst);
        self.handed_over.store(false, Ordering::SeqCst);
    }
    fn save_resume_now(&self) {
        *self.saved.lock().unwrap() = self.elsewhere();
    }
}

/// An app: it owns the cast mode and takes the reports from a queue.
struct App {
    cast: Cast,
    events: Receiver<CastEvent>,
    player: Arc<Waiting>,
    lan: Arc<LanHttp>,
    file: PathBuf,
    here: Vec<Here>,
    _dir: tempfile::TempDir,
}

impl App {
    fn new() -> App {
        let (tx, events) = channel();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("example.mp4");
        std::fs::write(&file, b"example video").unwrap();
        App {
            cast: Cast::new(Arc::new(move |event| {
                let _ = tx.send(event);
            })),
            events,
            player: Arc::new(Waiting {
                load: Mutex::new(Instant::now()),
                container: Mutex::new(Container::Mp4),
                elsewhere: Mutex::new(None),
                moved: Mutex::new(None),
                saved: Mutex::new(None),
                waiting: AtomicBool::new(false),
                hand_over: AtomicBool::new(false),
                handed_over: AtomicBool::new(false),
                ended: Mutex::new(None),
            }),
            lan: Arc::new(LanHttp::default()),
            file,
            here: Vec::new(),
            _dir: dir,
        }
    }

    fn request(&self, tv: &Fake) -> Request {
        Request {
            device: device(tv),
            path: self.file.clone(),
            title: "Example".into(),
            player: Some(self.player.clone()),
            ffmpeg: None,
            prefs: CastPrefs::default(),
            local: Local {
                position: 25.0,
                duration: 180.0,
                volume: 70.0,
                paused: false,
            },
            lan: Arc::clone(&self.lan),
            preflight: None,
        }
    }

    fn start(&mut self, tv: &Fake) {
        let outcome = self.cast.start(self.request(tv)).expect("no cast runs");
        self.take(outcome);
    }

    fn take(&mut self, outcome: Outcome) {
        self.here.extend(outcome.here);
    }

    /// Handles the reports until `done`.
    fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let end = Instant::now() + PATIENCE;
        while !done(self) {
            assert!(
                Instant::now() < end,
                "timed out waiting for {what}: {:?} {:?}",
                self.cast.view(),
                self.here
            );
            if let Ok(CastEvent::Session { id, report }) =
                self.events.recv_timeout(Duration::from_millis(20))
            {
                let outcome = self.cast.report(id, report, false);
                self.take(outcome);
            }
        }
    }

    fn until_playing(&mut self) {
        self.until("playing", |app| {
            app.cast
                .view()
                .is_some_and(|v| v.phase == Phase::Playing && v.volume == 20.0)
        });
    }

    fn left(&self) -> Option<Left> {
        self.here.iter().find_map(|h| match h {
            Here::Left(left) => Some(*left),
            _ => None,
        })
    }
}

fn device(tv: &Fake) -> CastDevice {
    let device = describe_device(renderer(tv).info().clone(), "127.0.0.1".parse().unwrap());
    // Every fake has the same identity in its description.
    CastDevice {
        key: tv.location(),
        ..device
    }
}

fn transport(tv: &Fake) -> String {
    tv.state.lock().unwrap().transport.clone()
}

#[test]
fn a_cast_plays_is_controlled_and_goes_back_to_the_player() {
    let tv = Fake::start_with_sink(SINK);
    let mut app = App::new();
    app.start(&tv);
    assert_eq!(app.here, [Here::Pause]);
    app.until_playing();
    app.until("the start position", |app| {
        app.player.elsewhere() == Some(25.0)
    });
    let outcome = app.cast.input(Input::SeekTo(40.0));
    assert!(outcome.changed);
    assert_eq!(app.cast.view().unwrap().position, 40.0);
    assert_eq!(app.player.elsewhere(), Some(40.0));
    app.until("the jump", |_| tv.state.lock().unwrap().rel_secs == 40);

    // The TV is slow to stop: nothing resumes here before it is silent.
    tv.state.lock().unwrap().stop_delay = Duration::from_millis(500);
    app.cast.input(Input::Stop);
    assert!(app.cast.view().unwrap().leaving);
    app.until("the end", |app| app.left().is_some());
    assert_eq!(transport(&tv), "STOPPED");
    assert_eq!(
        app.left(),
        Some(Left {
            resume: Resume::Play(40.0),
            message: None
        })
    );
    assert!(!app.cast.is_casting());
    assert_eq!(*app.player.ended.lock().unwrap(), None);
    let load = app.player.loaded_at().unwrap();
    assert_eq!(*app.player.moved.lock().unwrap(), Some((load, 40.0)));
}

#[test]
fn a_stop_while_connecting_never_makes_the_tv_play_and_the_next_start_works() {
    let (first, second) = (Fake::start_with_sink(SINK), Fake::start_with_sink(SINK));
    let mut app = App::new();
    app.start(&first);
    let again = app.request(&second);
    assert!(app.cast.start(again).is_none(), "one cast at a time");
    app.cast.input(Input::Stop);
    app.until("the end", |app| app.left().is_some());
    assert_eq!(
        app.left().unwrap().resume,
        Resume::AsBefore { paused: false }
    );
    app.here.clear();
    app.start(&second);
    app.until_playing();
    assert_ne!(transport(&first), "PLAYING", "{:?}", first.actions());
    assert_eq!(app.left(), None, "the first session's reports are ignored");
    app.cast.quit();
    assert!(app.cast.stops().wait(STOP_WAIT));
}

#[test]
fn a_new_file_waits_for_the_tv_and_a_cast_of_it_to_the_same_tv_is_not_stopped() {
    let tv = Fake::start_with_sink(SINK);
    let mut app = App::new();
    app.start(&tv);
    app.until_playing();
    tv.state.lock().unwrap().stop_delay = Duration::from_millis(300);
    let same = app.file.clone();
    assert_eq!(app.cast.file_loaded(&same), Outcome::default());
    let outcome = app.cast.file_loaded(&same.with_extension("mkv"));
    app.take(outcome);
    assert_eq!(
        app.left().unwrap().resume,
        Resume::NewFile {
            paused: true,
            at: Some(25.0)
        }
    );
    // The stop of the old session is on its way; the new session's load must come after it.
    app.start(&tv);
    app.until_playing();
    let actions = tv.actions();
    let last = |name: &str| actions.iter().rposition(|a| a == name).unwrap();
    assert!(last("Stop") < last("Play"), "{actions:?}");
    app.cast.quit();
    assert!(app.cast.stops().wait(STOP_WAIT));
    assert_eq!(transport(&tv), "STOPPED");
}

/// A cast whose file has just come to its end on the TV.
fn ended_on_the_tv(tv: &Fake) -> App {
    let mut app = App::new();
    app.cast.tvs.found(vec![device(tv)]);
    app.start(tv);
    app.until_playing();
    app.until("the jump to the start", |_| {
        tv.state.lock().unwrap().rel_secs == 25
    });
    tv.state.lock().unwrap().rel_secs = 178;
    app.until("the last seconds", |app| {
        app.player.elsewhere() == Some(178.0)
    });
    tv.state.lock().unwrap().transport = "STOPPED".into();
    app.until("the end", |app| app.left().is_some());
    let left = app.left().unwrap();
    assert_eq!(left.message, Some(Message::Ended));
    assert!(left.resume.paused());
    let load = app.player.loaded_at();
    assert_eq!(*app.player.ended.lock().unwrap(), load, "nobody paused it");
    app.here.clear();
    app
}

#[test]
fn the_next_file_can_follow_on_the_tv_where_the_file_ended() {
    let tv = Fake::start_with_sink(SINK);
    let mut app = ended_on_the_tv(&tv);
    let known = app.cast.tvs.list()[0].id;
    assert_eq!(app.cast.tv_for_next(), None, "nothing follows by itself");
    assert!(!app.player.waiting.load(Ordering::SeqCst));
    assert!(app.cast.next_file_follows());
    assert!(
        app.player.hand_over.load(Ordering::SeqCst),
        "the next file must not play here first"
    );
    assert_eq!(app.cast.tv_for_next(), None, "it has not loaded");
    app.player.handed_over.store(true, Ordering::SeqCst);
    let next = app.file.with_extension("mkv");
    let outcome = app.cast.file_loaded(&next);
    assert!(outcome.here.is_empty(), "{outcome:?}");
    assert_eq!(app.cast.tv_for_next(), Some(known));
    // The player waits for the TV: that is no pause of the user.
    let mut request = app.request(&tv);
    request.local.paused = true;
    let outcome = app.cast.start(request).unwrap();
    app.take(outcome);
    app.cast.next_file_done();
    assert_eq!(app.cast.tv_for_next(), None);
    assert!(!app.player.hand_over.load(Ordering::SeqCst));
    assert!(app.player.waiting.load(Ordering::SeqCst), "the TV has it");
    app.until_playing();
    app.cast.input(Input::Stop);
    app.until("the stop", |app| app.left().is_some());
    assert!(!app.left().unwrap().resume.paused());
    assert!(!app.player.waiting.load(Ordering::SeqCst));
    assert!(!app.cast.next_file_follows(), "that file did not end");
}

#[test]
fn a_next_file_that_does_not_open_leaves_the_player_free() {
    let tv = Fake::start_with_sink(SINK);
    let mut app = ended_on_the_tv(&tv);
    assert!(app.cast.next_file_follows());
    // The player gave it up; the user opens another file, which is not one for the TV.
    app.player.hand_over.store(false, Ordering::SeqCst);
    app.cast.file_loaded(&app.file.with_extension("mkv"));
    assert_eq!(app.cast.tv_for_next(), None);
    // Nothing is left of the old cast when a later file happens to be handed over by another one.
    app.player.handed_over.store(true, Ordering::SeqCst);
    assert_eq!(app.cast.tv_for_next(), None);
}

#[test]
fn dropping_the_cast_lets_the_player_start_again() {
    let tv = Fake::start_with_sink(SINK);
    let mut app = App::new();
    app.start(&tv);
    app.until_playing();
    let player = app.player.clone();
    assert!(player.waiting.load(Ordering::SeqCst));
    drop(app);
    assert!(!player.waiting.load(Ordering::SeqCst));
}

#[test]
fn closing_while_the_tv_loads_leaves_it_stopped() {
    let tv = Fake::start_with_sink(SINK);
    *tv.play_delay.lock().unwrap() = Duration::from_millis(400);
    let mut app = App::new();
    app.start(&tv);
    app.until("the load", |_| tv.actions().iter().any(|a| a == "Play"));
    app.cast.quit();
    assert!(app.cast.is_closed());
    assert!(app.cast.stops().wait(STOP_WAIT));
    assert_eq!(transport(&tv), "STOPPED", "{:?}", tv.actions());
    let again = app.request(&tv);
    assert!(app.cast.start(again).is_none());
}

#[test]
fn the_step_before_the_start_can_end_it() {
    let tv = Fake::start_with_sink(SINK);
    let mut app = App::new();
    let mut request = app.request(&tv);
    request.preflight = Some(Box::new(|_| Err(Failure::FirewallDeclined)));
    let outcome = app.cast.start(request).unwrap();
    app.take(outcome);
    app.until("the end", |app| app.left().is_some());
    assert_eq!(
        app.left(),
        Some(Left {
            resume: Resume::AsBefore { paused: false },
            message: Some(Message::Failed(Failure::FirewallDeclined)),
        })
    );
    assert!(tv.actions().is_empty(), "the TV was never asked anything");
}

#[test]
fn a_tv_that_refuses_the_file_ends_the_cast() {
    let tv = Fake::start_with_sink(SINK);
    tv.fault("SetAVTransportURI", 714, "Illegal MIME-type");
    let mut app = App::new();
    app.start(&tv);
    app.until("the end", |app| app.left().is_some());
    assert_eq!(
        app.left(),
        Some(Left {
            resume: Resume::Pause(25.0),
            message: Some(Message::Failed(Failure::Other)),
        })
    );
}

#[test]
fn without_ffmpeg_a_file_that_needs_it_is_refused_before_the_tv_hears_of_it() {
    // A remux needs ffmpeg as much as a conversion does.
    for container in [Container::Matroska, Container::Mp4] {
        let tv = Fake::start_with_sink(SINK);
        let mut app = App::new();
        let direct = container == Container::Mp4;
        *app.player.container.lock().unwrap() = container;
        app.start(&tv);
        if direct {
            app.until_playing();
            app.cast.quit();
            assert!(app.cast.stops().wait(STOP_WAIT));
            continue;
        }
        app.until("the end", |app| app.left().is_some());
        assert_eq!(
            app.left(),
            Some(Left {
                resume: Resume::AsBefore { paused: false },
                message: Some(Message::Failed(Failure::NoFfmpeg)),
            })
        );
        assert!(
            !tv.actions().iter().any(|a| a == "SetAVTransportURI"),
            "{:?}",
            tv.actions()
        );
    }
}

#[test]
fn a_tv_that_refuses_the_stop_is_not_played_over() {
    let tv = Fake::start_with_sink(SINK);
    let mut app = App::new();
    app.start(&tv);
    app.until_playing();
    tv.fault("Stop", 501, "Action Failed");
    app.cast.input(Input::Stop);
    app.until("the end", |app| app.left().is_some());
    let left = app.left().unwrap();
    assert!(left.resume.paused(), "{left:?}");
    assert_eq!(left.message, Some(Message::MayStillPlay));
}

/// How long the slow TV of the tests below takes to answer that it plays.
const SLOW: Duration = Duration::from_millis(5000);

/// An app casting to a TV that is slow to start: it has been told to play and has not answered.
fn starting_slowly() -> (Fake, App, Instant) {
    let tv = Fake::start_with_sink(SINK);
    *tv.play_delay.lock().unwrap() = SLOW;
    let mut app = App::new();
    app.start(&tv);
    app.until("the load", |_| tv.actions().iter().any(|a| a == "Play"));
    let asked = Instant::now();
    *tv.play_delay.lock().unwrap() = Duration::ZERO;
    (tv, app, asked)
}

/// Waits until the TV has answered the slow load and whatever follows has gone out.
fn after_the_slow_load(app: &mut App, asked: Instant) {
    app.until("the slow answer", |_| {
        asked.elapsed() > SLOW + Duration::from_millis(700)
    });
}

#[test]
fn a_stop_while_a_slow_tv_loads_gives_the_player_back_at_once() {
    let (tv, mut app, asked) = starting_slowly();
    app.cast.input(Input::Stop);
    app.until("the end", |app| app.left().is_some());
    assert!(asked.elapsed() < Duration::from_secs(2), "{asked:?}");
    assert_eq!(
        app.left().unwrap().resume,
        Resume::AsBefore { paused: false }
    );
    // The TV starts later all the same, and is stopped again.
    after_the_slow_load(&mut app, asked);
    assert_eq!(transport(&tv), "STOPPED", "{:?}", tv.actions());
    assert!(app.cast.stops().wait(STOP_WAIT));
}

#[test]
fn a_new_file_while_a_slow_tv_loads_plays_at_once() {
    let (tv, mut app, asked) = starting_slowly();
    let other = app.file.with_extension("mkv");
    let outcome = app.cast.file_loaded(&other);
    app.take(outcome);
    assert!(app.player.waiting.load(Ordering::SeqCst));
    app.until("the new file", |app| app.here.contains(&Here::PlayNewFile));
    assert!(asked.elapsed() < Duration::from_secs(2));
    assert!(!app.player.waiting.load(Ordering::SeqCst));
    after_the_slow_load(&mut app, asked);
    assert_eq!(transport(&tv), "STOPPED", "{:?}", tv.actions());
}

#[test]
fn the_same_tv_again_waits_for_the_slow_load_and_is_not_stopped_by_it() {
    let (tv, mut app, asked) = starting_slowly();
    app.cast.input(Input::Stop);
    app.until("the end", |app| app.left().is_some());
    // Cancelling works while it waits.
    app.here.clear();
    app.start(&tv);
    app.until("a moment", |_| {
        asked.elapsed() > Duration::from_millis(1500)
    });
    assert_eq!(app.cast.view().unwrap().phase, Phase::Connecting);
    app.cast.input(Input::Stop);
    app.until("the end of the second", |app| app.left().is_some());
    assert!(asked.elapsed() < Duration::from_secs(3));
    // The next one gets there.
    app.here.clear();
    app.start(&tv);
    app.until_playing();
    assert!(asked.elapsed() >= SLOW);
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(transport(&tv), "PLAYING", "{:?}", tv.actions());
    assert_eq!(app.left(), None);
    app.cast.quit();
    assert!(app.cast.stops().wait(STOP_WAIT));
}

#[test]
fn another_tv_does_not_wait_for_the_slow_load() {
    let (slow, mut app, asked) = starting_slowly();
    app.cast.input(Input::Stop);
    app.until("the end", |app| app.left().is_some());
    app.here.clear();
    let other = Fake::start_with_sink(SINK);
    app.start(&other);
    app.until_playing();
    assert!(asked.elapsed() < Duration::from_secs(3));
    after_the_slow_load(&mut app, asked);
    assert_eq!(
        (transport(&slow).as_str(), transport(&other).as_str()),
        ("STOPPED", "PLAYING")
    );
    app.cast.quit();
    assert!(app.cast.stops().wait(STOP_WAIT));
}

#[test]
fn closing_while_a_slow_tv_loads_takes_no_longer_than_ever() {
    let (tv, mut app, _) = starting_slowly();
    let began = Instant::now();
    app.cast.quit();
    app.cast.stops().wait(STOP_WAIT);
    assert!(began.elapsed() < STOP_WAIT + Duration::from_millis(300));
    assert_eq!(tv.actions().last().map(String::as_str), Some("Stop"));
}

#[test]
fn the_same_file_opened_again_keeps_the_position_of_the_tv_and_closing_saves_it() {
    let tv = Fake::start_with_sink(SINK);
    let mut app = App::new();
    app.start(&tv);
    app.until_playing();
    app.cast.input(Input::SeekTo(40.0));
    let again = Instant::now();
    *app.player.load.lock().unwrap() = again;
    *app.player.elsewhere.lock().unwrap() = None;
    let file = app.file.clone();
    assert_eq!(app.cast.file_loaded(&file), Outcome::default());
    assert_eq!(
        *app.player.elsewhere.lock().unwrap(),
        Some((again, 40.0)),
        "for the new load, at once"
    );
    app.cast.input(Input::SeekTo(50.0));
    app.cast.quit();
    assert_eq!(*app.player.saved.lock().unwrap(), Some(50.0));
    assert!(app.cast.stops().wait(STOP_WAIT));
}

#[test]
fn a_cast_that_ends_while_the_player_loads_another_file_only_undoes_the_pause() {
    let tv = Fake::start_with_sink(SINK);
    let mut app = App::new();
    app.start(&tv);
    app.until_playing();
    app.cast.input(Input::SeekTo(40.0));
    app.cast.input(Input::Stop);
    // The app has not said that a file is opening: the player knows.
    *app.player.load.lock().unwrap() = Instant::now();
    app.until("the end", |app| app.left().is_some());
    assert_eq!(
        app.left().unwrap().resume,
        Resume::NewFile {
            paused: false,
            at: Some(40.0)
        }
    );
}
