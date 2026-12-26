//! The controller of the core against a real player, through what Swift calls. Skipped when libmpv is
//! missing. The folders of the feature are the test's own.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use lanterna_core::speech::{Cue, SubtitleCache, cache_key_for_file};

use super::*;
use crate::{
    EditEnd, EditFailure, EditSaveEnd, EndReason, MediaInfo, MpvOption, PlaybackState,
    PlayerListener, Projection, SubtitleMode,
};

/// Passes on what the player reports, as Swift does.
struct Window {
    loaded: mpsc::Sender<MediaInfo>,
    shared: Arc<Mutex<Option<Arc<SpeechController>>>>,
    tracks: Arc<Mutex<Vec<Track>>>,
}

impl Window {
    fn controller(&self) -> Option<Arc<SpeechController>> {
        lock(&self.shared).clone()
    }
}

impl PlayerListener for Window {
    fn on_state_changed(&self, _: PlaybackState) {
        if let Some(controller) = self.controller() {
            controller.state_changed();
        }
    }
    fn on_file_loaded(&self, info: MediaInfo) {
        let _ = self.loaded.send(info);
    }
    fn on_end_of_file(&self, _: EndReason) {}
    fn on_error(&self, _: String) {}
    fn on_address_error(&self, _: String) {}
    fn on_playback_restarted(&self) {}
    fn on_tracks_changed(&self, tracks: Vec<Track>) {
        *lock(&self.tracks) = tracks.clone();
        if let Some(controller) = self.controller() {
            controller.tracks_changed(tracks);
        }
    }
    fn on_projection_changed(&self, _: Projection) {}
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
}

pub(crate) struct Host {
    settings: Mutex<Settings>,
    pub(crate) said: Mutex<Vec<SpeechMessage>>,
    pub(crate) changed: Mutex<Vec<bool>>,
    asked: Mutex<Vec<u64>>,
    withdrawn: Mutex<Vec<u64>>,
}

impl SpeechHost for Host {
    fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }
    fn update_settings(&self, settings: Settings) {
        *lock(&self.settings) = settings;
    }
    fn interface_language(&self) -> String {
        "en".into()
    }
    fn cast_active(&self) -> bool {
        false
    }
    fn message(&self, message: SpeechMessage, _: SpeechSeverity) {
        lock(&self.said).push(message);
    }
    fn ask(&self, id: u64, _: SpeechAnswers, _: String, _: Option<String>) {
        lock(&self.asked).push(id);
    }
    fn ask_withdraw(&self, id: u64) {
        lock(&self.withdrawn).push(id);
    }
    fn confirm_delete(&self, _: u64) {}
    fn settings_changed(&self) {}
    fn track_title(&self, translated: bool, language: Option<String>) -> String {
        format!("{translated} {language:?}")
    }
    fn auto_ask(&self, _: u64, _: String, _: String) {}
    fn auto_withdraw(&self, _: u64) {}
    fn working_changed(&self, _: bool) {}
    fn transcript_changed(&self, another_file: bool) {
        lock(&self.changed).push(another_file);
    }
    fn transcript_announce(&self, _: String) {}
}

/// The number of the file load is one for the whole application: one player at a time.
static ONE: Mutex<()> = Mutex::new(());

pub(crate) struct Bench {
    pub(crate) dir: tempfile::TempDir,
    player: Arc<Player>,
    pub(crate) host: Arc<Host>,
    pub(crate) controller: Arc<SpeechController>,
    window: Arc<Mutex<Option<Arc<SpeechController>>>>,
    loaded: mpsc::Receiver<MediaInfo>,
    tracks: Arc<Mutex<Vec<Track>>>,
    _one: MutexGuard<'static, ()>,
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.controller.shutdown();
        *lock(&self.window) = None;
        self.player.shutdown();
    }
}

/// Ten seconds of silence.
pub(crate) fn write_sound(path: &Path) {
    let samples = vec![0u8; 8000 * 2 * 10];
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + samples.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    for value in [1u16, 1] {
        wav.extend(value.to_le_bytes());
    }
    for value in [8000u32, 16000] {
        wav.extend(value.to_le_bytes());
    }
    for value in [2u16, 16] {
        wav.extend(value.to_le_bytes());
    }
    wav.extend(b"data");
    wav.extend((samples.len() as u32).to_le_bytes());
    wav.extend(samples);
    std::fs::write(path, wav).unwrap();
}

pub(crate) fn bench() -> Option<Bench> {
    let mpv = std::env::var("LANTERNA_MPV_DLL")
        .unwrap_or_else(|_| "/opt/homebrew/lib/libmpv.2.dylib".into());
    if !Path::new(&mpv).exists() {
        return None;
    }
    let one = lock(&ONE);
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().to_string_lossy().into_owned();
    let mut settings = crate::load_settings(folder.clone(), None).unwrap();
    settings.subtitle_mode = SubtitleMode::Auto;
    settings.translate_auto = false;
    settings.translate_never_ask = true;
    let window = Arc::new(Mutex::new(None));
    let tracks = Arc::<Mutex<Vec<Track>>>::default();
    let (sender, loaded) = mpsc::channel();
    let option = |key: &str, value: &str| MpvOption {
        key: key.into(),
        value: value.into(),
    };
    let player = Player::new(
        mpv,
        folder,
        false,
        vec![option("ao", "null"), option("vo", "null")],
        settings.clone(),
        Arc::new(Window {
            loaded: sender,
            shared: Arc::clone(&window),
            tracks: Arc::clone(&tracks),
        }),
        None,
    )
    .unwrap();
    let host = Arc::new(Host {
        settings: Mutex::new(settings),
        said: Mutex::default(),
        changed: Mutex::default(),
        asked: Mutex::default(),
        withdrawn: Mutex::default(),
    });
    let dirs = Dirs {
        models: dir.path().join("models"),
        subtitles: dir.path().join("subtitles"),
        data: dir.path().join("data"),
    };
    let shared = Shared::new(Arc::clone(&player.inner), host.clone(), dirs, None);
    let controller = Arc::new(SpeechController { shared });
    *lock(&window) = Some(Arc::clone(&controller));
    Some(Bench {
        dir,
        player,
        host,
        controller,
        window,
        loaded,
        tracks,
        _one: one,
    })
}

impl Bench {
    /// Subtitles generated earlier for `media`, up to its first five seconds.
    pub(crate) fn saved_for(&self, media: &Path) {
        let key = cache_key_for_file(media, 0, "auto").unwrap();
        let folder = self.dir.path().join("subtitles");
        let mut cache = SubtitleCache::open(&folder, &key, media);
        let cue = Cue {
            start: 1.0,
            end: 2.0,
            text: "Hello".into(),
        };
        cache.add_chunk((0.0, 5.0), vec![cue]).unwrap();
    }

    pub(crate) fn open(&self, media: &Path) {
        self.controller.opening();
        lock(&self.tracks).clear();
        self.player
            .open(media.to_string_lossy().into_owned())
            .unwrap();
        let info = self.loaded.recv_timeout(Duration::from_secs(20)).unwrap();
        self.controller.loaded(SpeechMedia {
            path: info.path,
            duration: info.duration,
            speech: true,
            transcript: true,
            tracks: info.tracks,
        });
        self.controller.state_changed();
    }

    pub(crate) fn wait(&self, what: &str, done: impl Fn(&Bench) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            assert!(
                Instant::now() < deadline,
                "{what}: {:?} {:?}",
                self.titles(),
                self.player.state().subtitle_track
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn titles(&self) -> Vec<String> {
        let tracks = lock(&self.tracks);
        tracks.iter().filter_map(|t| t.title.clone()).collect()
    }
}

#[test]
fn saved_subtitles_show_in_the_player_and_come_back_after_a_reload() {
    let Some(bench) = bench() else { return };
    let media = bench.dir.path().join("a.wav");
    write_sound(&media);
    bench.saved_for(&media);
    for _ in 0..2 {
        bench.open(&media);
        bench.wait("the saved subtitles are shown", |b| {
            b.player.state().subtitle_track.is_some() && b.titles() == ["false None"]
        });
    }
    assert!(lock(&bench.host.said).is_empty());
}

#[test]
fn a_generation_without_its_ffmpeg_says_so_and_ends() {
    let Some(bench) = bench() else { return };
    let media = bench.dir.path().join("a.wav");
    write_sound(&media);
    bench.open(&media);
    bench.wait("subtitles can be generated", |b| {
        b.controller.menu_state().can_generate || catalog::whisper_runtime().is_none()
    });
    if catalog::whisper_runtime().is_none() {
        return;
    }
    bench.controller.toggle_generation();
    let failed = SpeechMessage::Failed {
        fail: SpeechFail::MissingFfmpeg,
    };
    bench.wait("the failure is told", |b| {
        lock(&b.host.said).last() == Some(&failed)
    });
    assert_eq!(bench.controller.menu_state().run, SpeechRunMenu::Idle);
}

#[test]
fn an_open_that_comes_to_nothing_leaves_the_file_that_plays_as_it_is() {
    let Some(bench) = bench() else { return };
    if catalog::whisper_runtime().is_none() {
        return;
    }
    let media = bench.dir.path().join("a.wav");
    write_sound(&media);
    bench.open(&media);
    bench.wait("subtitles can be generated", |b| {
        b.controller.menu_state().can_generate
    });
    bench.controller.opening();
    assert!(!bench.controller.menu_state().can_generate);
    bench.controller.open_refused(false);
    assert!(bench.controller.menu_state().can_generate);
    bench.controller.closed();
    assert!(!bench.controller.menu_state().can_generate);
}

#[test]
fn a_subtitle_is_not_looked_for_in_the_file_the_player_went_to_by_itself() {
    let Some(bench) = bench() else { return };
    let media = bench.dir.path().join("a.wav");
    write_sound(&media);
    bench.open(&media);
    let events = Events::new();
    let platform = MacPlatform::new(Arc::clone(&events), None);
    let dirs = lock(&bench.controller.shared.state).driver.dirs().clone();
    let driver = Driver::new(platform, dirs);
    let find = |session, path: &Path| {
        let work = PlayerWork::FindSource {
            file: lanterna_core::speech::events::file_session(),
            session,
            path: path.to_string_lossy().into_owned(),
            track: 1,
        };
        driver.job(work).run(&bench.player.inner, "");
    };
    find(1, &bench.dir.path().join("b.wav"));
    find(2, &media);
    let answered: Vec<u64> = events
        .take()
        .into_iter()
        .filter_map(|e| match e {
            SpeechEvent::Translate(TranslateEvent::Source { session, .. }) => Some(session),
            _ => None,
        })
        .collect();
    assert_eq!(answered, [2]);
}

/// A question of a run, and the thread that waits for its answer.
fn asked_by_a_run(stop: &Arc<AtomicBool>) -> (Question, std::thread::JoinHandle<bool>) {
    let events = Events::new();
    let platform = MacPlatform::new(Arc::clone(&events), None);
    let stop = Arc::clone(stop);
    let asker = std::thread::spawn(move || {
        use lanterna_core::speech::platform::{Ask, Platform};
        let ask = Ask {
            session: 1,
            translation: false,
            kind: AskKind::Download,
            text: "Download?".into(),
        };
        platform.ask(ask, &stop)
    });
    let question = loop {
        if let Some(SpeechEvent::Ask { question, .. }) = events.take().pop() {
            break question;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    (question, asker)
}

/// Another file is opened while the question is on screen: it closes. One that was answered is
/// left alone.
#[test]
fn a_question_closes_when_the_run_that_asks_is_stopped() {
    let Some(bench) = bench() else { return };
    let shared = &bench.controller.shared;
    let stop = Arc::new(AtomicBool::new(false));
    let (question, asker) = asked_by_a_run(&stop);
    shared.ask(question);
    let id = lock(&bench.host.asked)[0];
    assert!(lock(&bench.host.withdrawn).is_empty());
    stop.store(true, Ordering::SeqCst);
    let end = Instant::now() + Duration::from_secs(10);
    while lock(&bench.host.withdrawn).is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(*lock(&bench.host.withdrawn), [id]);
    assert!(!asker.join().unwrap());

    let stop = Arc::new(AtomicBool::new(false));
    let (question, asker) = asked_by_a_run(&stop);
    shared.ask(question);
    let answered = lock(&bench.host.asked)[1];
    bench.controller.answer(answered, true);
    assert!(asker.join().unwrap());
    stop.store(true, Ordering::SeqCst);
    std::thread::sleep(WITHDRAW_POLL * 3);
    assert_eq!(*lock(&bench.host.withdrawn), [id]);
}
