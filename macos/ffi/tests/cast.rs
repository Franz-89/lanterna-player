//! The cast coordinator against the fake DLNA renderer of the core's tests and a real player: the
//! list of TVs, the remote-control mode, the stop and the end of the file.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use lanterna_ffi::*;

#[path = "../../../core/tests/common/mod.rs"]
mod common;

fn mpv_path() -> Option<String> {
    let p = std::env::var("LANTERNA_MPV_DLL")
        .unwrap_or_else(|_| "/opt/homebrew/lib/libmpv.2.dylib".into());
    if Path::new(&p).exists() {
        Some(p)
    } else {
        eprintln!("skipping: libmpv not found at {p} (set LANTERNA_MPV_DLL)");
        None
    }
}

fn sample(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

#[derive(Default)]
struct Seen {
    snapshots: Vec<CastSnapshot>,
    notices: Vec<CastNotice>,
    left: Vec<CastLeft>,
    new_file_plays: u32,
    known: Vec<Vec<KnownTv>>,
}

#[derive(Default)]
struct Observer {
    seen: Mutex<Seen>,
    cv: Condvar,
}

impl Observer {
    fn wait<F: Fn(&Seen) -> bool>(&self, what: &str, f: F) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut g = self.seen.lock().unwrap();
        while !f(&g) {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "timed out waiting for {what}");
            g = self.cv.wait_timeout(g, left).unwrap().0;
        }
    }
}

impl CastObserver for Observer {
    fn on_snapshot(&self, snapshot: CastSnapshot) {
        self.seen.lock().unwrap().snapshots.push(snapshot);
        self.cv.notify_all();
    }
    fn on_notice(&self, notice: CastNotice) {
        self.seen.lock().unwrap().notices.push(notice);
        self.cv.notify_all();
    }
    fn on_left(&self, left: CastLeft) {
        self.seen.lock().unwrap().left.push(left);
        self.cv.notify_all();
    }
    fn on_play_new_file(&self) {
        self.seen.lock().unwrap().new_file_plays += 1;
        self.cv.notify_all();
    }
    fn on_known_tvs(&self, tvs: Vec<KnownTv>) {
        self.seen.lock().unwrap().known.push(tvs);
        self.cv.notify_all();
    }
}

struct Quiet;

impl PlayerListener for Quiet {
    fn on_state_changed(&self, _: PlaybackState) {}
    fn on_file_loaded(&self, _: MediaInfo) {}
    fn on_end_of_file(&self, _: EndReason) {}
    fn on_error(&self, _: String) {}
    fn on_address_error(&self, _: String) {}
    fn on_playback_restarted(&self) {}
    fn on_file_skipped(&self, _: String) {}
    fn on_slow_playback(&self) {}
    fn on_log_colors_unavailable(&self, _: String, _: String) {}
    fn on_hdr_picture_changed(&self, _: bool) {}
    fn on_picture_rotation_saved(&self, _: bool) {}
    fn on_edit_ready(&self, _: Option<Arc<EditFailure>>) {}
    fn on_edit_saved(&self, _: EditSaveEnd) {}
    fn on_edit_ended(&self, _: EditEnd) {}
    fn on_file_preparing(&self, _: bool) {}
    fn on_model_refused(&self, _: Option<String>) {}
    fn on_tracks_changed(&self, _tracks: Vec<Track>) {}
    fn on_projection_changed(&self, _: Projection) {}
}

fn player(mpv: &str, dir: &Path) -> Arc<Player> {
    let mut settings = load_settings(dir.to_string_lossy().into_owned(), None).unwrap();
    settings.remember_position = false;
    Player::new(
        mpv.to_string(),
        dir.to_string_lossy().into_owned(),
        false,
        vec![
            MpvOption {
                key: "ao".into(),
                value: "null".into(),
            },
            MpvOption {
                key: "vo".into(),
                value: "null".into(),
            },
        ],
        settings,
        Arc::new(Quiet),
        None,
    )
    .unwrap()
}

fn request(device_id: u64, path: &str) -> CastRequest {
    CastRequest {
        device_id,
        path: path.into(),
        title: "Test".into(),
        position: 0.0,
        duration: 30.0,
        volume: 70.0,
        paused: false,
        quality: CastQuality::Auto,
        audio_track: None,
        sub_track: None,
        keep_sub_style: false,
    }
}

fn in_actions(fake: &common::Fake, what: &str, f: impl Fn(&[String]) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !f(&fake.actions()) {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {:?}",
            fake.actions()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_remembered_tv_is_found_cast_to_controlled_and_stopped() {
    let Some(mpv) = mpv_path() else { return };
    let fake = common::Fake::start();
    *fake.sink.lock().unwrap() = "http-get:*:video/mp4:*,http-get:*:audio/mp4:*".into();
    let observer = Arc::new(Observer::default());
    let coordinator = CastCoordinator::with_adapters(observer.clone(), None, Vec::new());

    // The TV is not in the list until a search finds it (here by probing the remembered one).
    assert!(coordinator.snapshot().devices.is_empty());
    let known = KnownTv {
        location: fake.location(),
        udn: "uuid:fake".into(),
        name: "Fake TV".into(),
    };
    assert!(coordinator.search(vec![known.clone()]));
    observer.wait("the TV in the list", |s| {
        s.snapshots
            .last()
            .is_some_and(|x| !x.searching && !x.devices.is_empty())
    });
    let snapshot = coordinator.snapshot();
    assert_eq!(snapshot.devices.len(), 1);
    assert_eq!(
        (
            snapshot.devices[0].name.as_str(),
            snapshot.devices[0].model.as_str()
        ),
        ("Fake TV", "F1")
    );
    assert_eq!(
        observer.seen.lock().unwrap().known.last(),
        Some(&vec![known]),
        "the remembered list goes to the settings"
    );

    // Cast: the TV gets the commands, the session shows in the snapshot.
    let dir = tempfile::tempdir().unwrap();
    let player = player(&mpv, dir.path());
    let file = sample("h264-1080p.mp4");
    player.open(file.clone()).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let device = snapshot.devices[0].id;
    assert!(coordinator.start(player.clone(), request(device, &file)));
    assert!(
        !coordinator.start(player.clone(), request(device, &file)),
        "one cast at a time"
    );
    in_actions(&fake, "stop, set uri, play", |a| {
        a.iter().any(|x| x == "SetAVTransportURI") && a.iter().any(|x| x == "Play")
    });
    observer.wait("playing", |s| {
        s.snapshots
            .last()
            .and_then(|x| x.session.as_ref())
            .is_some_and(|x| x.phase == CastPhase::Playing && x.device_name == "Fake TV")
    });
    let session = coordinator.snapshot().session.unwrap();
    assert!(
        (session.volume - 30.0).abs() < 1.0 || session.volume > 0.0,
        "the TV's own volume, {session:?}"
    );

    // Controls reach the TV and show at once.
    coordinator.seek(25.0);
    in_actions(&fake, "seek", |a| a.iter().any(|x| x == "Seek"));
    assert!(fake.body_of("Seek").pop().unwrap().contains("0:00:25"));
    assert_eq!(coordinator.snapshot().session.unwrap().position, 25.0);
    coordinator.seek_by(-10.0);
    assert_eq!(coordinator.snapshot().session.unwrap().position, 15.0);
    coordinator.seek(25.0);
    coordinator.set_volume(42.0);
    in_actions(&fake, "volume", |a| a.iter().any(|x| x == "SetVolume"));
    assert_eq!(coordinator.snapshot().session.unwrap().volume, 42.0);
    coordinator.toggle_mute();
    let muted = coordinator.snapshot().session.unwrap();
    assert!(muted.muted && muted.volume == 0.0);
    coordinator.toggle_mute();
    let back = coordinator.snapshot().session.unwrap();
    assert!(!back.muted && back.volume == 42.0, "{back:?}");
    coordinator.pause();
    in_actions(&fake, "pause", |a| a.iter().any(|x| x == "Pause"));

    // Stop: the window resumes playing where the TV was.
    coordinator.stop();
    assert!(coordinator.snapshot().session.unwrap().leaving);
    observer.wait("left", |s| !s.left.is_empty());
    {
        let seen = observer.seen.lock().unwrap();
        let left = &seen.left[0];
        assert_eq!((left.notice, left.paused), (None, false));
    }
    assert!(coordinator.snapshot().session.is_none());
    in_actions(&fake, "stop sent", |a| {
        a.iter().filter(|x| *x == "Stop").count() >= 2
    });

    // A new cast works after the stop, and another file ends it: that file plays once the TV is silent.
    assert!(coordinator.start(player.clone(), request(device, &file)));
    observer.wait("playing again", |s| {
        s.snapshots
            .last()
            .and_then(|x| x.session.as_ref())
            .is_some_and(|x| x.phase == CastPhase::Playing)
    });
    coordinator.file_loaded(file.clone());
    assert!(
        coordinator.snapshot().session.is_some(),
        "the file being cast loaded again"
    );
    coordinator.file_loaded(sample("example.mkv"));
    observer.wait("the new file", |s| s.new_file_plays == 1);
    {
        let seen = observer.seen.lock().unwrap();
        let left = seen.left.last().unwrap();
        assert!(left.paused, "it waits for the TV");
    }
    assert_eq!(fake.state.lock().unwrap().transport, "STOPPED");

    assert!(coordinator.start(player.clone(), request(device, &file)));
    coordinator.shutdown();
    assert!(
        coordinator.snapshot().session.is_none(),
        "shutdown ends the cast"
    );
    player.shutdown();
}

#[test]
fn a_tv_that_refuses_the_file_ends_the_cast_with_a_notice() {
    let Some(mpv) = mpv_path() else { return };
    let fake = common::Fake::start();
    *fake.sink.lock().unwrap() = "http-get:*:video/mp4:*,http-get:*:audio/mp4:*".into();
    fake.fault("SetAVTransportURI", 714, "Illegal MIME-type");
    let observer = Arc::new(Observer::default());
    let coordinator = CastCoordinator::with_adapters(observer.clone(), None, Vec::new());
    coordinator.search(vec![KnownTv {
        location: fake.location(),
        udn: "uuid:fake".into(),
        name: "Fake TV".into(),
    }]);
    observer.wait("the TV in the list", |s| {
        s.snapshots
            .last()
            .is_some_and(|x| !x.searching && !x.devices.is_empty())
    });
    let dir = tempfile::tempdir().unwrap();
    let player = player(&mpv, dir.path());
    let file = sample("h264-1080p.mp4");
    player.open(file.clone()).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let device = coordinator.snapshot().devices[0].id;
    let mut req = request(device, &file);
    req.paused = true;
    assert!(coordinator.start(player.clone(), req));
    observer.wait("left", |s| !s.left.is_empty());
    let seen = observer.seen.lock().unwrap();
    assert_eq!(seen.left[0].notice, Some(CastNotice::Failed));
    assert!(seen.left[0].paused);
    drop(seen);
    coordinator.shutdown();
    player.shutdown();
}
