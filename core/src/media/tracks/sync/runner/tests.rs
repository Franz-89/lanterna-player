use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use super::*;
use crate::error::CoreError;
use crate::media::tracks::TrackKind;
use crate::speech::source::TrackSource;

type RunFn =
    dyn Fn(&AtomicBool, &super::super::Progress) -> Result<Synced, SyncError> + Send + Sync;

struct Fake {
    prepare: fn() -> crate::Result<Option<SyncRequest>>,
    run: Box<RunFn>,
    apply: fn() -> crate::Result<bool>,
    applied: Mutex<Vec<String>>,
}

fn request() -> SyncRequest {
    SyncRequest {
        generation: 1,
        subtitle_id: 2,
        audio_id: 1,
        media: PathBuf::from("clip.mkv"),
        source: TrackSource::Embedded { ff_index: 3 },
        duration: 60.0,
        audio_index: 0,
        audio_ff_index: None,
        loses_styling: false,
        cache: PathBuf::new(),
    }
}

fn synced() -> Synced {
    Synced {
        file: PathBuf::from("synced.srt"),
        correction: Correction {
            shift_ms: -2500,
            variable: false,
            ratio: 1.0,
        },
        loses_styling: true,
    }
}

impl Fake {
    fn working() -> Fake {
        Fake {
            prepare: || Ok(Some(request())),
            run: Box::new(|_, _| Ok(synced())),
            apply: || Ok(true),
            applied: Mutex::default(),
        }
    }

    fn running(
        run: impl Fn(&AtomicBool, &super::super::Progress) -> Result<Synced, SyncError>
        + Send
        + Sync
        + 'static,
    ) -> Fake {
        Fake {
            run: Box::new(run),
            ..Fake::working()
        }
    }
}

impl SyncHost for Fake {
    fn prepare(&self, _: &str, _: PathBuf) -> crate::Result<Option<SyncRequest>> {
        (self.prepare)()
    }

    fn apply(
        &self,
        _: &SyncRequest,
        _: Synced,
        title: String,
        _: &AtomicBool,
    ) -> crate::Result<bool> {
        lock(&self.applied).push(title);
        (self.apply)()
    }

    fn run(
        &self,
        _: &SyncRequest,
        _: &Path,
        stop: &Arc<AtomicBool>,
        progress: &super::super::Progress,
    ) -> Result<Synced, SyncError> {
        (self.run)(stop, progress)
    }
}

fn job() -> SyncJob {
    SyncJob {
        path: "clip.mkv".into(),
        cache: PathBuf::new(),
        ffmpeg: std::env::current_exe().ok(),
    }
}

fn begin(host: &Arc<Fake>) -> (SyncRunner, Receiver<SyncEvent>, RunId) {
    let runner = SyncRunner::default();
    let (events, id) = begin_on(&runner, host);
    (runner, events, id)
}

fn begin_on(runner: &SyncRunner, host: &Arc<Fake>) -> (Receiver<SyncEvent>, RunId) {
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let id = runner
        .start(Arc::clone(host), job(), move |event| {
            let _ = lock(&tx).send(event);
        })
        .unwrap();
    (rx, id)
}

const WAIT: Duration = Duration::from_secs(5);
const QUIET: Duration = Duration::from_millis(300);

fn next(events: &Receiver<SyncEvent>) -> SyncEvent {
    events.recv_timeout(WAIT).expect("an event")
}

fn ready(events: &Receiver<SyncEvent>) -> SyncReady {
    match next(events) {
        SyncEvent::Ready(_, ready) => *ready,
        other => panic!("expected Ready, got {other:?}"),
    }
}

fn finished(events: &Receiver<SyncEvent>) -> SyncOutcome {
    match next(events) {
        SyncEvent::Finished(_, outcome) => outcome,
        other => panic!("expected Finished, got {other:?}"),
    }
}

fn waits_for_stop(stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_second_run_is_busy_until_the_first_ends() {
    let host = Arc::new(Fake::working());
    let (runner, events, _) = begin(&host);
    let again = runner.start(Arc::clone(&host), job(), |_| {});
    assert_eq!(again.unwrap_err(), StartError::Busy);
    ready(&events).apply(&*host, "x".into());
    assert!(matches!(finished(&events), SyncOutcome::Done(_)));
    assert!(runner.start(Arc::clone(&host), job(), |_| {}).is_ok());
}

#[test]
fn a_missing_ffmpeg_refuses_the_start_and_takes_no_slot() {
    let host = Arc::new(Fake::working());
    let runner = SyncRunner::default();
    for ffmpeg in [None, Some(PathBuf::from("no-such-ffmpeg"))] {
        let job = SyncJob { ffmpeg, ..job() };
        let result = runner.start(Arc::clone(&host), job, |_| panic!("no event"));
        assert_eq!(result.unwrap_err(), StartError::MissingFfmpeg);
    }
    assert_eq!(runner.progress(), None);
    assert!(runner.start(Arc::clone(&host), job(), |_| {}).is_ok());
}

#[test]
fn progress_carries_the_run_and_the_menu_follows_it() {
    let host = Arc::new(Fake::running(|_, progress| {
        progress(10);
        progress(40);
        Ok(synced())
    }));
    let (runner, events, id) = begin(&host);
    for percent in [10, 40] {
        let SyncEvent::Progress(got, shown) = next(&events) else {
            panic!("expected progress");
        };
        assert_eq!((got, shown), (id, percent));
    }
    assert_eq!(runner.progress(), Some(40));
    let ready = ready(&events);
    assert!(runner.is_current(id));
    ready.apply(&*host, "x".into());
    assert!(matches!(finished(&events), SyncOutcome::Done(_)));
    assert_eq!(runner.progress(), None);
    assert!(!runner.is_current(id));
}

#[test]
fn cancelling_while_it_aligns_reports_nothing() {
    let host = Arc::new(Fake::running(|stop, _| {
        waits_for_stop(stop);
        Err(SyncError::Cancelled)
    }));
    let (runner, events, _) = begin(&host);
    assert!(runner.cancel());
    assert!(!runner.cancel());
    assert!(events.recv_timeout(QUIET).is_err());
    assert_eq!(runner.progress(), None);
    assert!(runner.start(Arc::clone(&host), job(), |_| {}).is_ok());
}

#[test]
fn a_result_that_finishes_after_the_cancel_is_not_offered() {
    let host = Arc::new(Fake::running(|stop, _| {
        waits_for_stop(stop);
        Ok(synced())
    }));
    let (runner, events, _) = begin(&host);
    runner.cancel();
    assert!(events.recv_timeout(QUIET).is_err());
}

#[test]
fn a_cancel_after_the_result_was_applied_still_reports_it_done() {
    let host = Arc::new(Fake::working());
    let (runner, events, id) = begin(&host);
    let ready = ready(&events);
    assert!(runner.cancel());
    assert!(runner.was_cancelled(id));
    ready.apply(&*host, "x".into());
    let SyncOutcome::Done(applied) = finished(&events) else {
        panic!("expected done");
    };
    assert_eq!(applied.correction.shift_ms, -2500);
    assert!(applied.loses_styling);
}

#[test]
fn a_refusal_after_the_cancel_stays_silent() {
    let host = Arc::new(Fake {
        apply: || Ok(false),
        ..Fake::working()
    });
    let (runner, events, _) = begin(&host);
    let ready = ready(&events);
    runner.cancel();
    ready.apply(&*host, "x".into());
    assert!(events.recv_timeout(QUIET).is_err());
}

#[test]
fn ready_comes_once_and_before_the_apply() {
    let host = Arc::new(Fake::working());
    let (_, events, _) = begin(&host);
    let ready = ready(&events);
    assert!(lock(&host.applied).is_empty());
    ready.apply(&*host, "Synchronized".into());
    assert_eq!(*lock(&host.applied), ["Synchronized"]);
    assert!(matches!(finished(&events), SyncOutcome::Done(_)));
    assert!(events.recv_timeout(QUIET).is_err());
}

#[test]
fn a_run_that_cannot_be_prepared_ends_as_tracks_changed() {
    for prepare in [
        (|| Ok(None)) as fn() -> crate::Result<Option<SyncRequest>>,
        || Err(CoreError::InvalidArgument("x".into())),
    ] {
        let host = Arc::new(Fake {
            prepare,
            ..Fake::working()
        });
        let (_, events, _) = begin(&host);
        assert_eq!(
            finished(&events),
            SyncOutcome::Failed(SyncFailure::TracksChanged)
        );
    }
}

#[test]
fn each_refusal_of_the_alignment_has_its_failure() {
    let cases = [
        (Refusal::NoSpeech, SyncFailure::NoSpeech),
        (Refusal::CueRange, SyncFailure::CueRange),
        (Refusal::PoorMatch, SyncFailure::PoorMatch),
        (Refusal::TracksChanged, SyncFailure::TracksChanged),
    ];
    for (refusal, failure) in cases {
        let host = Arc::new(Fake::running(move |_, _| Err(refusal.into())));
        let (_, events, _) = begin(&host);
        assert_eq!(finished(&events), SyncOutcome::Failed(failure));
    }
}

#[test]
fn a_read_error_or_a_panic_ends_as_read_failed() {
    let failing = Fake::running(|_, _| Err(SyncError::Failed("ffmpeg".into())));
    let panicking = Fake::running(|_, _| panic!("boom"));
    for host in [failing, panicking] {
        let (_, events, _) = begin(&Arc::new(host));
        assert_eq!(
            finished(&events),
            SyncOutcome::Failed(SyncFailure::ReadFailed)
        );
    }
}

#[test]
fn the_player_refusing_the_result_ends_the_run_with_its_reason() {
    let refused = Arc::new(Fake {
        apply: || Ok(false),
        ..Fake::working()
    });
    let failed = Arc::new(Fake {
        apply: || Err(CoreError::InvalidArgument("x".into())),
        ..Fake::working()
    });
    for (host, failure) in [
        (refused, SyncFailure::TracksChanged),
        (failed, SyncFailure::ReadFailed),
    ] {
        let (_, events, _) = begin(&host);
        ready(&events).apply(&*host, "x".into());
        assert_eq!(finished(&events), SyncOutcome::Failed(failure));
    }
}

#[test]
fn the_events_of_an_earlier_run_are_not_current_in_the_next() {
    let host = Arc::new(Fake::running(|stop, _| {
        waits_for_stop(stop);
        Err(SyncError::Cancelled)
    }));
    let runner = SyncRunner::default();
    let (_, first) = begin_on(&runner, &host);
    runner.cancel();
    let (_, second) = begin_on(&runner, &host);
    assert_ne!(first, second);
    assert!(!runner.is_current(first));
    assert!(runner.is_current(second));
    assert!(runner.was_cancelled(first));
    assert!(!runner.was_cancelled(second));
    runner.cancel();
}

fn track(id: i64, kind: TrackKind, codec: &str, external: bool) -> Track {
    Track {
        id,
        kind,
        title: None,
        lang: None,
        codec: Some(codec.into()),
        default: false,
        forced: false,
        external,
        albumart: false,
        image: false,
    }
}

fn facts<'a>(path: &'a str, tracks: &'a [Track]) -> SyncFacts<'a> {
    SyncFacts {
        path,
        tracks,
        audio_track: Some(1),
        subtitle_track: Some(2),
        insta360_preview: false,
    }
}

fn tracks() -> Vec<Track> {
    vec![
        track(1, TrackKind::Audio, "aac", false),
        track(2, TrackKind::Subtitle, "subrip", false),
    ]
}

fn absolute() -> &'static str {
    if cfg!(windows) {
        "C:\\clip.mkv"
    } else {
        "/clip.mkv"
    }
}

#[test]
fn a_text_subtitle_of_a_local_file_can_be_synchronized() {
    assert!(can_sync_subtitles(&facts(absolute(), &tracks())));
}

#[test]
fn a_relative_path_or_an_insta360_preview_cannot_be_synchronized() {
    let tracks = tracks();
    assert!(!can_sync_subtitles(&facts("clip.mkv", &tracks)));
    let preview = SyncFacts {
        insta360_preview: true,
        ..facts(absolute(), &tracks)
    };
    assert!(!can_sync_subtitles(&preview));
}

#[test]
fn without_an_audio_stream_or_a_selected_text_subtitle_there_is_nothing_to_synchronize() {
    let tracks = tracks();
    let no_audio = SyncFacts {
        audio_track: None,
        ..facts(absolute(), &tracks)
    };
    assert!(!can_sync_subtitles(&no_audio));
    let unselected = SyncFacts {
        subtitle_track: None,
        ..facts(absolute(), &tracks)
    };
    assert!(!can_sync_subtitles(&unselected));
    let pictures = [
        track(1, TrackKind::Audio, "aac", false),
        track(2, TrackKind::Subtitle, "hdmv_pgs_subtitle", false),
    ];
    assert!(!can_sync_subtitles(&facts(absolute(), &pictures)));
}
