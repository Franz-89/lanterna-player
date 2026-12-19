use super::*;
use crate::cast::{AudioAction, CastMode, Container, SubAction, VideoAction};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

/// A controller that records what it is told and answers as configured.
#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<&'static str>>,
    /// Flipped to true by `cast` (a stop arriving while the TV loads).
    cancel_during_cast: Option<Arc<AtomicBool>>,
    fail_cast: bool,
    volume: Option<u8>,
    position: Option<f64>,
    /// `disconnect` blocks until this channel is released or closed.
    disconnect_gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl Fake {
    fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().clone()
    }
}

fn plan(reasons: Vec<Reason>) -> CastPlan {
    CastPlan {
        mode: CastMode::Direct,
        video: VideoAction::Copy,
        audio: AudioAction::None,
        subtitles: SubAction::None,
        container: Container::Mp4,
        reasons,
    }
}

fn media() -> CastMedia {
    CastMedia {
        container: Container::Mp4,
        duration: None,
        video: None,
        audio: Vec::new(),
        subtitles: Vec::new(),
    }
}

fn source() -> CastSource {
    CastSource {
        path: PathBuf::from("a.mp4"),
        title: "a".into(),
        cover: None,
        start_at: 0.0,
    }
}

impl CastTarget for Fake {
    fn cast(&self, _: &CastMedia, _: CastSource, _: &CastPrefs) -> Result<CastPlan, CastError> {
        self.calls.lock().unwrap().push("cast");
        if let Some(flag) = &self.cancel_during_cast {
            flag.store(true, Ordering::SeqCst);
        }
        if self.fail_cast {
            Err(CastError::NoEncoder)
        } else {
            Ok(plan(vec![Reason::VideoBitDepth(10)]))
        }
    }
    fn stop(&self) -> Option<f64> {
        self.calls.lock().unwrap().push("stop");
        self.position
    }
    fn volume(&self) -> Option<u8> {
        self.calls.lock().unwrap().push("volume");
        self.volume
    }
    fn disconnect(&self) {
        let gate = self.disconnect_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.recv();
        }
        self.calls.lock().unwrap().push("disconnect");
    }
}

fn load(controller: &Fake, cancel: &Arc<AtomicBool>) -> Vec<String> {
    let mut out = Vec::new();
    load_current(
        controller,
        &media(),
        source(),
        &CastPrefs::default(),
        || cancel.load(Ordering::SeqCst),
        &mut |e| out.push(format!("{e:?}")),
    );
    out
}

#[test]
fn load_reports_started_before_volume() {
    let fake = Fake {
        volume: Some(30),
        ..Fake::default()
    };
    let out = load(&fake, &Arc::new(AtomicBool::new(false)));
    assert_eq!(
        out,
        vec![
            format!(
                "{:?}",
                JobEvent::Started {
                    reasons: vec![Reason::VideoBitDepth(10)]
                }
            ),
            "Volume(30)".to_string()
        ]
    );
    assert_eq!(fake.calls(), ["cast", "volume"]);
}

#[test]
fn load_without_volume_reports_only_started() {
    let out = load(&Fake::default(), &Arc::new(AtomicBool::new(false)));
    assert_eq!(out.len(), 1);
    assert!(out[0].starts_with("Started"));
}

#[test]
fn cancelled_while_loading_stops_the_tv_and_reports_nothing() {
    let cancel = Arc::new(AtomicBool::new(false));
    let fake = Fake {
        cancel_during_cast: Some(Arc::clone(&cancel)),
        volume: Some(10),
        ..Fake::default()
    };
    let out = load(&fake, &cancel);
    assert!(out.is_empty());
    assert_eq!(fake.calls(), ["cast", "stop"]);
}

#[test]
fn failure_is_reported_unless_cancelled() {
    let fake = Fake {
        fail_cast: true,
        ..Fake::default()
    };
    assert_eq!(
        load(&fake, &Arc::new(AtomicBool::new(false))),
        vec![format!("{:?}", JobEvent::Failed(CastError::NoEncoder))]
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let fake = Fake {
        fail_cast: true,
        cancel_during_cast: Some(Arc::clone(&cancel)),
        ..Fake::default()
    };
    assert!(load(&fake, &cancel).is_empty());
    assert_eq!(
        fake.calls(),
        ["cast"],
        "a failed load leaves nothing to stop"
    );
}

#[test]
fn disconnect_within_waits_for_the_close() {
    let fake = Arc::new(Fake::default());
    disconnect_within(Arc::clone(&fake), Duration::from_secs(5), || ());
    assert_eq!(fake.calls(), ["disconnect"]);
}

#[test]
fn disconnect_within_gives_up_after_the_limit_but_the_close_goes_on() {
    let (release, gate) = channel();
    let fake = Arc::new(Fake {
        disconnect_gate: Mutex::new(Some(gate)),
        ..Fake::default()
    });
    let counter = Arc::new(AtomicUsize::new(0));
    struct Ticket(Arc<AtomicUsize>);
    impl Drop for Ticket {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    let held = Arc::clone(&counter);
    // The fake close is blocked until the test releases it, so the wait can only end by timing out.
    disconnect_within(Arc::clone(&fake), Duration::from_millis(50), move || {
        held.fetch_add(1, Ordering::SeqCst);
        Ticket(held)
    });
    assert!(
        fake.calls().is_empty(),
        "returned at the limit, the close has not finished"
    );
    assert_eq!(
        counter.load(Ordering::SeqCst),
        1,
        "ticket still held while the close runs"
    );
    release.send(()).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while counter.load(Ordering::SeqCst) > 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        counter.load(Ordering::SeqCst),
        0,
        "ticket dropped when the close ends"
    );
    assert_eq!(fake.calls(), ["disconnect"]);
}

#[test]
fn stop_in_background_stops_reports_then_disconnects() {
    let fake = Arc::new(Fake {
        position: Some(12.5),
        ..Fake::default()
    });
    let (tx, rx) = channel();
    let seen = Arc::clone(&fake);
    stop_in_background(Some(Arc::clone(&fake)), (), move |p| {
        tx.send((p, seen.calls())).unwrap()
    });
    let (position, calls_at_report) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(position, Some(12.5));
    assert_eq!(calls_at_report, ["stop"], "reported before the disconnect");
    let end = Instant::now() + Duration::from_secs(5);
    while fake.calls().len() < 2 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(fake.calls(), ["stop", "disconnect"]);
}

#[test]
fn stop_in_background_without_controller_still_reports() {
    let (tx, rx) = channel();
    stop_in_background::<Fake>(None, (), move |p| tx.send(p).unwrap());
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), None);
}

#[test]
fn relay_forwards_every_event() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let relay = Relay(move |tv: Tv| sink.lock().unwrap().push(tv));
    relay.state(TransportState::Playing);
    relay.position(Some(1.0), Some(2.0));
    relay.loaded();
    relay.error(CommandKind::Play, DlnaError::Unsupported("x".into()));
    relay.subtitle_unavailable("why".into());
    relay.no_connection();
    assert_eq!(
        *seen.lock().unwrap(),
        vec![
            Tv::State(TransportState::Playing),
            Tv::Position(Some(1.0), Some(2.0)),
            Tv::Loaded,
            Tv::Error(CommandKind::Play),
            Tv::SubtitleUnavailable,
            Tv::NoConnection
        ]
    );
}

// ---- Recasts ----

/// A job that records, in a shared log, that it ran (by name) and in which order.
struct TestJob {
    name: &'static str,
    slot: ControllerSlot<Fake>,
    cancel: Arc<AtomicBool>,
    log: Arc<Mutex<Vec<String>>>,
    /// Called inside `cast`, to queue another request while this one runs.
    during: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    failed: Arc<AtomicBool>,
    /// Called the first time `cancelled` is asked: a request that lands right after the controller
    /// was published, before the start begins to cast.
    on_cancel_check: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl TestJob {
    fn new(
        name: &'static str,
        slot: &ControllerSlot<Fake>,
        log: &Arc<Mutex<Vec<String>>>,
    ) -> TestJob {
        TestJob {
            name,
            slot: Arc::clone(slot),
            cancel: Arc::new(AtomicBool::new(false)),
            log: Arc::clone(log),
            during: Mutex::new(None),
            failed: Arc::new(AtomicBool::new(false)),
            on_cancel_check: Mutex::new(None),
        }
    }
}

impl RecastJob for TestJob {
    type Controller = Fake;
    fn cancelled(&self) -> bool {
        if let Some(f) = self.on_cancel_check.lock().unwrap().take() {
            f();
        }
        self.cancel.load(Ordering::SeqCst)
    }
    fn slot(&self) -> &ControllerSlot<Fake> {
        &self.slot
    }
    fn cast(&self, _: &Fake) {
        self.log.lock().unwrap().push(self.name.to_string());
        if let Some(f) = self.during.lock().unwrap().take() {
            f();
        }
    }
    fn spawn_failed(&self) {
        self.failed.store(true, Ordering::SeqCst);
    }
}

fn wait_for(log: &Arc<Mutex<Vec<String>>>, n: usize) {
    let end = Instant::now() + Duration::from_secs(5);
    while log.lock().unwrap().len() < n && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn settle(recasts: &Recasts<TestJob>) {
    let end = Instant::now() + Duration::from_secs(5);
    while recasts.lock().running && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn connected_slot() -> ControllerSlot<Fake> {
    Arc::new(Mutex::new(Some(Arc::new(Fake::default()))))
}

#[test]
fn request_while_connecting_waits_for_the_start() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let slot: ControllerSlot<Fake> = Arc::new(Mutex::new(None));
    let recasts = Recasts::new();
    recasts.request(TestJob::new("a", &slot, &log));
    std::thread::sleep(Duration::from_millis(50));
    assert!(
        log.lock().unwrap().is_empty(),
        "no controller yet: nothing runs"
    );
    assert!(!recasts.lock().running);
    // The start finishes connecting: the request that came meanwhile wins over the start's own job.
    let start = TestJob::new("start", &slot, &log);
    recasts.run_connected(&start, Arc::new(Fake::default()));
    assert_eq!(*log.lock().unwrap(), ["a"]);
    assert!(!recasts.lock().running);
    assert!(controller_of(&slot).is_some());
}

#[test]
fn start_casts_its_own_job_when_nothing_was_requested() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let slot: ControllerSlot<Fake> = Arc::new(Mutex::new(None));
    let recasts = Recasts::new();
    recasts.run_connected(
        &TestJob::new("start", &slot, &log),
        Arc::new(Fake::default()),
    );
    assert_eq!(*log.lock().unwrap(), ["start"]);
    assert!(!recasts.lock().running);
}

#[test]
fn cancelled_start_closes_and_unpublishes_the_controller() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let slot: ControllerSlot<Fake> = Arc::new(Mutex::new(None));
    let recasts = Recasts::new();
    let start = TestJob::new("start", &slot, &log);
    start.cancel.store(true, Ordering::SeqCst);
    let fake = Arc::new(Fake::default());
    recasts.run_connected(&start, Arc::clone(&fake));
    assert!(log.lock().unwrap().is_empty());
    assert!(controller_of(&slot).is_none());
    assert_eq!(fake.calls(), ["disconnect"]);
}

#[test]
fn requests_during_a_cast_coalesce_to_the_latest() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let slot = connected_slot();
    let recasts = Recasts::new();
    let first = TestJob::new("first", &slot, &log);
    {
        let (r, s, l) = (Arc::clone(&recasts), Arc::clone(&slot), Arc::clone(&log));
        *first.during.lock().unwrap() = Some(Box::new(move || {
            r.request(TestJob::new("second", &s, &l));
            r.request(TestJob::new("third", &s, &l));
        }));
    }
    recasts.request(first);
    wait_for(&log, 2);
    settle(&recasts);
    assert_eq!(
        *log.lock().unwrap(),
        ["first", "third"],
        "the middle request is replaced, the order kept"
    );
    assert!(!recasts.lock().running);
}

#[test]
fn cancelled_pending_request_is_dropped() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let slot = connected_slot();
    let recasts = Recasts::new();
    let first = TestJob::new("first", &slot, &log);
    {
        let (r, s, l) = (Arc::clone(&recasts), Arc::clone(&slot), Arc::clone(&log));
        *first.during.lock().unwrap() = Some(Box::new(move || {
            let later = TestJob::new("later", &s, &l);
            later.cancel.store(true, Ordering::SeqCst);
            r.request(later);
        }));
    }
    recasts.request(first);
    wait_for(&log, 1);
    settle(&recasts);
    assert_eq!(*log.lock().unwrap(), ["first"]);
    assert!(recasts.lock().pending.is_none());
}

#[test]
fn controller_removed_before_the_queued_cast_ends_the_drain() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let slot = connected_slot();
    let recasts = Recasts::new();
    let first = TestJob::new("first", &slot, &log);
    {
        let (r, s, l) = (Arc::clone(&recasts), Arc::clone(&slot), Arc::clone(&log));
        *first.during.lock().unwrap() = Some(Box::new(move || {
            r.request(TestJob::new("second", &s, &l));
            take_controller(&s);
        }));
    }
    recasts.request(first);
    settle(&recasts);
    assert_eq!(*log.lock().unwrap(), ["first"]);
    assert!(!recasts.lock().running);
}

#[test]
fn stop_in_background_keeps_the_sink_alive_until_after_the_disconnect() {
    struct Spy(Arc<Fake>);
    impl Drop for Spy {
        fn drop(&mut self) {
            self.0.calls.lock().unwrap().push("sink dropped");
        }
    }
    let fake = Arc::new(Fake::default());
    let spy = Spy(Arc::clone(&fake));
    stop_in_background(Some(Arc::clone(&fake)), (), move |_| {
        let _ = &spy;
    });
    let end = Instant::now() + Duration::from_secs(5);
    while fake.calls().len() < 3 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(fake.calls(), ["stop", "disconnect", "sink dropped"]);
}

#[test]
fn request_right_after_publishing_the_controller_does_not_start_a_second_load() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let slot: ControllerSlot<Fake> = Arc::new(Mutex::new(None));
    let recasts = Recasts::new();
    let start = TestJob::new("start", &slot, &log);
    {
        let (r, s, l) = (Arc::clone(&recasts), Arc::clone(&slot), Arc::clone(&log));
        *start.on_cancel_check.lock().unwrap() = Some(Box::new(move || {
            r.request(TestJob::new("newer", &s, &l));
            // If the request started its own worker, give it the time to load first.
            let end = Instant::now() + Duration::from_millis(200);
            while l.lock().unwrap().is_empty() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
        }));
    }
    recasts.run_connected(&start, Arc::new(Fake::default()));
    settle(&recasts);
    assert_eq!(
        *log.lock().unwrap(),
        ["newer"],
        "one load only, with the latest choices"
    );
    assert!(!recasts.lock().running);
}

#[test]
fn start_position_keeps_the_local_position_in_the_middle() {
    assert_eq!(start_position(600.0, 3600.0), 600.0);
    assert_eq!(start_position(0.0, 3600.0), 0.0);
    // Unknown duration: nothing says it is near the end.
    assert_eq!(start_position(100.0, 0.0), 100.0);
}

#[test]
fn start_position_restarts_a_finished_file_from_the_beginning() {
    // In the last margin, at 99 %, and at the very end: the TV would stop at once.
    assert_eq!(start_position(3575.0, 3600.0), 0.0);
    assert_eq!(start_position(3564.0, 3600.0), 0.0);
    assert_eq!(start_position(3600.0, 3600.0), 0.0);
}
