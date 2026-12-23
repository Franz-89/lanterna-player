//! The event thread against a real controller (and a real player: the test skips when libmpv is missing).

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use super::*;
use crate::{
    EndReason, MediaInfo, MpvOption, PlaybackState, PlayerListener, Projection, SpeechAnswers,
    SpeechMessage, SpeechSeverity,
};

struct Quiet;

impl PlayerListener for Quiet {
    fn on_state_changed(&self, _: PlaybackState) {}
    fn on_file_loaded(&self, _: MediaInfo) {}
    fn on_end_of_file(&self, _: EndReason) {}
    fn on_error(&self, _: String) {}
    fn on_address_error(&self, _: String) {}
    fn on_playback_restarted(&self) {}
    fn on_tracks_changed(&self, _: Vec<Track>) {}
    fn on_projection_changed(&self, _: Projection) {}
    fn on_slow_playback(&self) {}
    fn on_log_colors_unavailable(&self, _: String, _: String) {}
    fn on_hdr_picture_changed(&self, _: bool) {}
    fn on_picture_rotation_saved(&self, _: bool) {}
}

struct Host(Settings);

impl SpeechHost for Host {
    fn settings(&self) -> Settings {
        self.0.clone()
    }
    fn update_settings(&self, _: Settings) {}
    fn interface_language(&self) -> String {
        "en".into()
    }
    fn cast_active(&self) -> bool {
        false
    }
    fn message(&self, _: SpeechMessage, _: SpeechSeverity) {}
    fn ask(&self, _: u64, _: SpeechAnswers, _: String, _: Option<String>) {}
    fn confirm_delete(&self, _: u64) {}
    fn settings_changed(&self) {}
    fn track_title(&self, _: bool, _: Option<String>) -> String {
        String::new()
    }
    fn auto_ask(&self, _: u64, _: String, _: String) {}
    fn auto_withdraw(&self, _: u64) {}
    fn working_changed(&self, _: bool) {}
}

fn controller(dir: &Path) -> Option<Arc<SpeechController>> {
    let mpv = std::env::var("LANTERNA_MPV_DLL")
        .unwrap_or_else(|_| "/opt/homebrew/lib/libmpv.2.dylib".into());
    if !Path::new(&mpv).exists() {
        return None;
    }
    let settings = crate::load_settings(dir.to_string_lossy().into_owned(), None).unwrap();
    let player = Player::new(
        mpv,
        dir.to_string_lossy().into_owned(),
        false,
        vec![MpvOption {
            key: "ao".into(),
            value: "null".into(),
        }],
        settings.clone(),
        Arc::new(Quiet),
        None,
    )
    .unwrap();
    Some(SpeechController::new(
        player,
        Arc::new(Host(settings)),
        HashMap::new(),
        None,
    ))
}

#[test]
fn a_translation_leaving_its_download_does_not_lock_the_state_against_itself() {
    let dir = tempfile::tempdir().unwrap();
    let Some(controller) = controller(dir.path()) else {
        return;
    };
    let shared = Arc::clone(&controller.shared);
    lock(&shared.inner).t_run = Some(TRun {
        session: 7,
        path: "a.mkv".into(),
        phase: TPhase::Downloading,
        percent: 40,
        handle: Handle::new(),
        generated: None,
    });
    // On its own thread: a self-deadlock must fail the test, not hang the suite.
    let (done, finished) = mpsc::channel();
    let worker = Arc::clone(&shared);
    std::thread::spawn(move || {
        worker.on_translate_event(TranslateEvent::Phase {
            session: 7,
            phase: TPhase::Starting,
        });
        let _ = done.send(());
    });
    assert!(
        finished.recv_timeout(Duration::from_secs(10)).is_ok(),
        "the event thread blocked on the state it already holds"
    );
    assert_eq!(
        lock(&shared.inner).t_run.as_ref().map(|r| r.phase),
        Some(TPhase::Starting)
    );
    controller.shutdown();
}

#[test]
fn events_after_the_shutdown_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let Some(controller) = controller(dir.path()) else {
        return;
    };
    let shared = Arc::clone(&controller.shared);
    {
        let mut inner = lock(&shared.inner);
        inner.auto.shutting_down = true;
        inner.t_run = Some(TRun {
            session: 3,
            path: "a.mkv".into(),
            phase: TPhase::Translating,
            percent: 10,
            handle: Handle::new(),
            generated: None,
        });
    }
    shared.on_translate_event(TranslateEvent::Phase {
        session: 3,
        phase: TPhase::Waiting,
    });
    assert_eq!(
        lock(&shared.inner).t_run.as_ref().map(|r| r.phase),
        Some(TPhase::Translating)
    );
}

#[test]
fn an_engine_that_went_away_is_looked_at_again_once_and_then_the_opt_in_ends() {
    let dir = tempfile::tempdir().unwrap();
    let Some(controller) = controller(dir.path()) else {
        return;
    };
    let shared = Arc::clone(&controller.shared);
    // The last look said that everything is there; the run finds a part gone. `loading` keeps the flow
    // from starting anything by itself while the test looks.
    {
        let mut inner = lock(&shared.inner);
        inner.auto.loading = true;
        inner.auto.enabling = true;
    }
    let ends = |session: u64| {
        let before = {
            let mut inner = lock(&shared.inner);
            inner.auto.session = Some(session);
            inner.auto.missing = Some(false);
            inner.auto.probe
        };
        shared.on_translate_event(TranslateEvent::Finished {
            session,
            outcome: TOutcome::NotReady,
        });
        let inner = lock(&shared.inner);
        (inner.auto.probe - before, inner.auto.enabling)
    };
    let run = |session| TRun {
        session,
        path: "a.mkv".into(),
        phase: TPhase::Preparing,
        percent: 0,
        handle: Handle::new(),
        generated: None,
    };
    lock(&shared.inner).t_run = Some(run(1));
    assert_eq!(ends(1), (1, true), "looked at again, the opt-in goes on");
    lock(&shared.inner).t_run = Some(run(2));
    assert_eq!(ends(2), (1, false), "the second time it gives up");
    controller.shutdown();
}
