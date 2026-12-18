//! The generated and translated subtitles of the Mac app: what the menu shows, what a run does to the
//! player (the subtitle track it adds), and the questions it asks. The worker threads live in
//! `speech/`; this is the Rust twin of the window code of the Windows and Linux apps. Swift only draws:
//! it reports the playback (`loaded`, `tracks_changed`, `state_changed`, `opening`), reads
//! `menu_state`, and implements [`SpeechHost`] to show messages and questions.
//!
//! Threading: every method can be called from any thread; the host is called from any thread too and
//! must hop to the main thread itself. No lock is held while the host is called.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard};

use lanterna_core as lc;
use lanterna_core::speech::catalog;
use lanterna_core::speech::source::{TrackSource, track_source};
use lanterna_core::speech::lang;

mod auto_flow;

use crate::speech::auto::FollowAction;
use crate::speech::coord::Feed;
use auto_flow::{AutoState, SubtitleSource};
use crate::speech::form::{self, Form};
use crate::speech::legacy::{self, OnlineSettings, TranslationEngine};
use crate::speech::service;
use crate::speech::logic::{self, TranslateAvail};
use crate::speech::translate::{self, Source};
use crate::speech::worker::{self, Handle};
use crate::speech::{
    self, AskKind, Dirs, Events, Fail, Outcome, Part, Phase, Question, SpeechEvent, TFail, TOutcome, TPhase,
    TranslateEvent, keyring,
};
use crate::{Player, Settings, Track};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------- what Swift sees

/// The loaded file, as the speech features need it.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SpeechMedia {
    pub path: String,
    pub duration: f64,
    /// A video (not an audio file).
    pub is_video: bool,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SpeechFail {
    Network,
    Corrupt,
    Disk,
    Extract,
    Unavailable,
    Engine,
    MissingFfmpeg,
    Unknown,
}

impl From<Fail> for SpeechFail {
    fn from(f: Fail) -> Self {
        match f {
            Fail::Network => SpeechFail::Network,
            Fail::Corrupt => SpeechFail::Corrupt,
            Fail::Disk => SpeechFail::Disk,
            Fail::Extract => SpeechFail::Extract,
            Fail::Unavailable => SpeechFail::Unavailable,
            Fail::Engine => SpeechFail::Engine,
            Fail::MissingFfmpeg => SpeechFail::MissingFfmpeg,
            Fail::Unknown => SpeechFail::Unknown,
        }
    }
}

/// A message for the on-screen display. Swift owns the words (the shared translation files).
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum SpeechMessage {
    Starting,
    Done,
    Stopped,
    DownloadCancelled,
    DownloadingEngine { percent: u32 },
    DownloadingModel { percent: u32 },
    Failed { fail: SpeechFail },
    Deleted,
    DeleteFailed,
    DeleteBusy,
    TranslateStarting,
    TranslateStopped,
    TranslateDone,
    TranslateDownloading { percent: u32 },
    /// A failed translation; `reason` is already in words (the service's reason).
    TranslateFailed { reason: String },
    TranslateDownloadFailed { fail: SpeechFail },
    TranslateEngineFailed,
    TranslateSourceFailed,
    TranslateSetupMissing,
    TranslateUnknown,
    MissingFfmpeg,
    KeyNotSaved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SpeechSeverity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SpeechAnswers {
    /// "Download" and "Cancel".
    Download,
    /// "Continue" and "Cancel".
    Continue,
    /// "OK" and "Cancel".
    Ok,
}

impl From<AskKind> for SpeechAnswers {
    fn from(k: AskKind) -> Self {
        match k {
            AskKind::Download => SpeechAnswers::Download,
            AskKind::Continue => SpeechAnswers::Continue,
            AskKind::Ok => SpeechAnswers::Ok,
        }
    }
}

/// What the app provides to the speech features. Implemented in Swift.
#[uniffi::export(with_foreign)]
pub trait SpeechHost: Send + Sync {
    /// The settings as they are now.
    fn settings(&self) -> Settings;
    fn update_settings(&self, settings: Settings);
    /// The language code of the interface (for the language subtitles are translated into).
    fn interface_language(&self) -> String;
    /// A TV is playing the file: nothing is generated or translated meanwhile.
    fn cast_active(&self) -> bool;
    fn message(&self, message: SpeechMessage, severity: SpeechSeverity);
    /// A question of a run: show it and call `SpeechController::answer(id, yes)`.
    fn ask(&self, id: u64, answers: SpeechAnswers, text: String, link: Option<String>);
    /// The user asked to delete the models (`megabytes` of them): ask, then call `answer_delete`.
    fn confirm_delete(&self, megabytes: u64);
    /// The menu entries changed (a run started, progressed or ended; a track was added).
    fn menu_changed(&self);
    /// The rows of the settings (space used, service) changed.
    fn settings_changed(&self);
    /// The online service has to be set up: open its dialog.
    fn setup_online(&self);
    /// The title of the subtitle track this controller adds: `Generated (Italian)` when `translated`
    /// is false (the language of the speech, if known), `Italian (translated)` when it is true.
    fn track_title(&self, translated: bool, language: Option<String>) -> String;
    /// The subtitles shown are in another language than the one wanted: ask whether to translate them
    /// (`source` and `target` are language codes) and call `SpeechController::answer_auto(id, ...)`.
    fn auto_ask(&self, id: u64, source: String, target: String);
    /// The question `id` no longer applies: close it. It is still answered (with `withdrawn` set).
    fn auto_withdraw(&self, id: u64);
    /// Whether the position being watched has no translation yet while an automatic translation runs:
    /// the indicator "Translating subtitles..." shows exactly then.
    fn working_changed(&self, visible: bool);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SpeechRunMenu {
    Idle,
    Downloading { percent: u32 },
    Generating { percent: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TranslateRunMenu {
    Idle,
    Downloading { percent: u32 },
    Translating { percent: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TranslateAvailability {
    Ready,
    SameLanguage,
    Pictures,
    NoSubtitle,
}

impl From<TranslateAvail> for TranslateAvailability {
    fn from(a: TranslateAvail) -> Self {
        match a {
            TranslateAvail::Ready => TranslateAvailability::Ready,
            TranslateAvail::SameLanguage => TranslateAvailability::SameLanguage,
            TranslateAvail::Pictures => TranslateAvailability::Pictures,
            TranslateAvail::NoSubtitle => TranslateAvailability::NoSubtitle,
        }
    }
}

/// What the Subtitles menu needs.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SpeechMenuState {
    pub run: SpeechRunMenu,
    /// The spoken language fixed by the user (`None`: detect).
    pub language: Option<String>,
    /// "Generate subtitles…" can be chosen (or "Stop" while a run goes).
    pub can_generate: bool,
    pub translate_run: TranslateRunMenu,
    /// The code of the language subtitles are translated into.
    pub translate_target: String,
    pub translate: TranslateAvailability,
}

/// The fields of the dialog of the online translation service.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct OnlineForm {
    pub service: String,
    pub address: String,
    pub model: String,
    pub key: String,
}

/// What the dialog needs to know about a form before it is tested or saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct OnlineCheck {
    /// A service, a valid address and a model: the form can be tested and saved.
    pub usable: bool,
    /// A key would go in clear text to another computer: refused.
    pub key_in_clear: bool,
}

/// Why the dialog of the online service could not test or save: the reason, in words.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum OnlineError {
    #[error("{message}")]
    Failed { message: String },
}

impl From<String> for OnlineError {
    fn from(message: String) -> Self {
        OnlineError::Failed { message }
    }
}

/// A service the dialog offers.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct OnlineService {
    pub id: String,
    /// The name in the dialog, in words (service names are brand names, except the local ones).
    pub name: String,
    pub address: String,
    pub model: String,
}

// ---------------------------------------------------------------- state

struct Run {
    session: u64,
    audio_index: u32,
    phase: Phase,
    percent: u8,
    handle: Handle,
}

/// A subtitle track this controller keeps in the player (the generated one, or the translated one).
#[derive(Default)]
struct TrackState {
    path: String,
    /// The SRT the track should show.
    srt: PathBuf,
    /// The SRT added to the player last, and the one being added now.
    loaded: Option<PathBuf>,
    in_flight: Option<PathBuf>,
    id: Option<i64>,
    adding: bool,
    reload: bool,
}

impl TrackState {
    fn reset_swap(&mut self) {
        self.adding = false;
        self.reload = false;
        self.in_flight = None;
    }
}

struct TRun {
    session: u64,
    path: String,
    phase: TPhase,
    percent: u8,
    handle: Handle,
    /// The cache entry of the generated text this run follows, if any.
    generated: Option<String>,
}

#[derive(Clone)]
struct Follow {
    /// Started by the automatic translation: it goes on only while that is still wanted.
    automatic: bool,
    path: String,
    key: String,
}

#[derive(Default)]
struct Inner {
    media: Option<SpeechMedia>,
    // generation
    run: Option<Run>,
    next_session: u64,
    track: Option<TrackState>,
    language: Option<String>,
    stream: Option<u32>,
    pending: Option<(Option<String>, Option<u32>)>,
    audio_id: Option<i64>,
    audio: Option<u32>,
    check_for: Option<String>,
    deleting: bool,
    local: bool,
    // translation
    t_run: Option<TRun>,
    t_next: u64,
    t_track: Option<TrackState>,
    t_target: Option<String>,
    setting_up: bool,
    t_pending: Option<translate::Config>,
    follow: Option<Follow>,
    // automatic translation
    auto: AutoState,
}

struct Shared {
    player: Arc<lc::Player>,
    host: Arc<dyn SpeechHost>,
    events: Arc<Events>,
    dirs: Dirs,
    feed: Arc<Feed>,
    ffmpeg: Option<PathBuf>,
    position: Arc<AtomicU64>,
    t_position: Arc<AtomicU64>,
    inner: Mutex<Inner>,
    questions: Mutex<HashMap<u64, Question>>,
    next_question: AtomicU64,
    /// One swap of a subtitle track at a time.
    swap: Mutex<()>,
    /// One step of the automatic translation at a time: its decisions read and then act on the player.
    auto_gate: Mutex<()>,
    me: Mutex<Option<std::sync::Weak<Shared>>>,
}

/// The speech features of one window.
#[derive(uniffi::Object)]
pub struct SpeechController {
    shared: Arc<Shared>,
}

// ---------------------------------------------------------------- helpers shared with the tests

/// The external subtitle tracks of the player that were loaded from `path`: id and whether selected.
fn external_tracks(player: &lc::Player, path: &str) -> Vec<(i64, bool)> {
    let Some(count) = player.mpv_property("track-list/count").ok().and_then(|c| c.trim().parse::<usize>().ok()) else {
        return Vec::new();
    };
    (0..count)
        .filter_map(|i| {
            let property = |name: &str| player.mpv_property(&format!("track-list/{i}/{name}")).ok();
            if property("type")? != "sub" || property("external-filename")? != path {
                return None;
            }
            Some((property("id")?.trim().parse().ok()?, property("selected").is_some_and(|s| s.trim() == "yes")))
        })
        .collect()
}

/// Puts `add` into the player as a subtitle track titled `title` and takes out the earlier tracks
/// made from the files in `remove`. What is selected stays as it was: the new track is selected when
/// one of the removed ones was, or when `select_new`; otherwise the selection is put back, because
/// mpv's own `auto` would pick the new track when nothing is selected. Returns the id of the new
/// track. Blocks on the player.
fn swap_track(player: &lc::Player, remove: &[String], add: &str, title: &str, select_new: bool) -> lc::Result<Option<i64>> {
    let before = player.mpv_property("sid").ok().map(|s| s.trim().to_string());
    let mut was_selected = false;
    for path in remove {
        for (id, selected) in external_tracks(player, path) {
            was_selected |= selected;
            let _ = player.mpv_command(&["sub-remove", &id.to_string()]);
        }
    }
    player.mpv_command(&["sub-add", add, "auto", title])?;
    let id = external_tracks(player, add).first().map(|t| t.0);
    match (id, was_selected || select_new) {
        (Some(id), true) => {
            let _ = player.mpv_command(&["set", "sid", &id.to_string()]);
        }
        (_, false) => {
            // Back to what was there. Set without looking first: mpv may pick the new track a moment
            // after `sub-add` returns, so what `sid` says right now proves nothing.
            let restore = before.filter(|s| s != "auto").unwrap_or_else(|| "no".to_string());
            let _ = player.mpv_command(&["set", "sid", &restore]);
        }
        (None, true) => {}
    }
    Ok(id)
}

/// The stream and cache tag of the subtitle track `id` of the loaded file.
fn resolve_track_source(player: &lc::Player, id: i64) -> Result<(TrackSource, String), String> {
    let media = player.cast_media().map_err(|e| e.to_string())?;
    let stream = media.subtitles.iter().find(|s| s.id == id).ok_or("the subtitle track is gone")?;
    let source = track_source(stream)?;
    let tag = match &source {
        TrackSource::Embedded { ff_index } => format!("e{ff_index}"),
        TrackSource::Srt(path) | TrackSource::Convert(path) => translate::file_tag(path),
    };
    Ok((source, tag))
}

fn lc_track(t: &Track) -> lc::Track {
    lc::Track {
        id: t.id,
        kind: match t.kind {
            crate::TrackKind::Video => lc::TrackKind::Video,
            crate::TrackKind::Audio => lc::TrackKind::Audio,
            crate::TrackKind::Subtitle => lc::TrackKind::Subtitle,
        },
        title: t.title.clone(),
        lang: t.lang.clone(),
        codec: t.codec.clone(),
        default: t.default,
        forced: t.forced,
        external: t.external,
        albumart: t.albumart,
    }
}

/// What the subtitle shown is, as a translation source: the generated text (by the key of its cache
/// entry), or the track of the player. The generated track counts only once the player gave it a number.
fn subtitle_source(inner: &Inner, st: &lc::PlaybackState) -> Option<SubtitleSource> {
    let generated = inner.track.as_ref().filter(|t| t.id.is_some() && t.id == st.subtitle_track);
    match generated {
        Some(track) => track
            .loaded
            .as_ref()
            .unwrap_or(&track.srt)
            .file_stem()
            .map(|stem| SubtitleSource::Generated(stem.to_string_lossy().into_owned())),
        None => st.subtitle_track.map(SubtitleSource::Track),
    }
}

fn lc_tracks(media: &SpeechMedia) -> Vec<lc::Track> {
    media.tracks.iter().map(lc_track).collect()
}

fn initial_form(s: &OnlineSettings) -> Form {
    let id = s.service.clone().unwrap_or_else(|| service::SERVICES[0].id.to_string());
    let preset = Form::preset(&id);
    Form {
        address: s.address.clone().unwrap_or(preset.address),
        model: s.model.clone().unwrap_or(preset.model),
        ..Form::preset(&id)
    }
}

fn configured_form(s: &OnlineSettings) -> Option<Form> {
    let id = s.service.clone()?;
    service::find(&id)?;
    let form = initial_form(s);
    form.is_complete().then_some(form)
}

fn failure_message(fail: TFail) -> SpeechMessage {
    match fail {
        TFail::Service(f) => SpeechMessage::TranslateFailed { reason: form::failure_text(f) },
        TFail::Download(f) => SpeechMessage::TranslateDownloadFailed { fail: f.into() },
        TFail::Engine => SpeechMessage::TranslateEngineFailed,
        TFail::Source => SpeechMessage::TranslateSourceFailed,
        TFail::Setup => SpeechMessage::TranslateSetupMissing,
        TFail::MissingFfmpeg => SpeechMessage::MissingFfmpeg,
        TFail::Unknown => SpeechMessage::TranslateUnknown,
    }
}

// ---------------------------------------------------------------- the controller

#[uniffi::export]
impl SpeechController {
    /// `texts` are the interface texts the worker threads put into questions (see `strings`).
    #[uniffi::constructor]
    pub fn new(
        player: Arc<Player>,
        host: Arc<dyn SpeechHost>,
        texts: HashMap<String, String>,
        ffmpeg_path: Option<String>,
    ) -> Arc<SpeechController> {
        crate::strings::set_texts(texts);
        let events = Events::new();
        let shared = Arc::new(Shared {
            player: Arc::clone(&player.inner),
            host,
            events: Arc::clone(&events),
            dirs: Dirs::resolve(),
            feed: Arc::new(Feed::default()),
            ffmpeg: ffmpeg_path.filter(|p| !p.is_empty()).map(PathBuf::from),
            position: Arc::new(AtomicU64::new(0f64.to_bits())),
            t_position: Arc::new(AtomicU64::new(0f64.to_bits())),
            inner: Mutex::new(Inner { next_session: 1, t_next: 1, ..Inner::default() }),
            questions: Mutex::new(HashMap::new()),
            next_question: AtomicU64::new(1),
            swap: Mutex::new(()),
            auto_gate: Mutex::new(()),
            me: Mutex::new(None),
        });
        *lock(&shared.me) = Some(Arc::downgrade(&shared));
        // The events of the worker threads are handled on a thread of their own, in order.
        let (wake, woken) = channel::<()>();
        let wake = Mutex::new(wake);
        events.set_waker(move || {
            let _ = lock(&wake).send(());
        });
        let weak = Arc::downgrade(&shared);
        let spawned = std::thread::Builder::new().name("lanterna-speech-events".into()).spawn(move || {
            while woken.recv().is_ok() {
                let Some(shared) = weak.upgrade() else { return };
                for event in shared.events.take() {
                    shared.on_event(event);
                }
            }
        });
        if let Err(e) = spawned {
            log::warn!("speech: cannot start the event thread: {e}");
        }
        Arc::new(SpeechController { shared })
    }

    /// The texts changed (another interface language).
    pub fn set_texts(&self, texts: HashMap<String, String>) {
        crate::strings::set_texts(texts);
    }

    // ----- the playback, as Swift reports it

    /// A file is about to be opened: whatever was started for the one before is stale.
    pub fn opening(&self) {
        self.shared.opening();
    }

    /// A file was loaded.
    pub fn loaded(&self, media: SpeechMedia) {
        self.shared.loaded(media);
    }

    /// The track list of the loaded file changed.
    pub fn tracks_changed(&self, tracks: Vec<Track>) {
        {
            let mut inner = lock(&self.shared.inner);
            if let Some(media) = inner.media.as_mut() {
                media.tracks = tracks;
            }
        }
        self.shared.state_changed();
        self.shared.auto_check();
        self.shared.host.menu_changed();
    }

    /// The playback state changed (position, audio track, subtitle track).
    pub fn state_changed(&self) {
        self.shared.state_changed();
        self.shared.auto_check();
    }

    /// The window is closing: nothing may keep running.
    pub fn shutdown(&self) {
        self.shared.auto_shutdown();
        self.shared.cancel_speech(false);
        self.shared.cancel_translate(false);
    }

    // ----- the menu

    pub fn menu_state(&self) -> SpeechMenuState {
        self.shared.menu_state()
    }

    /// "Generate subtitles…" or "Stop".
    pub fn toggle_generation(&self) {
        let running = lock(&self.shared.inner).run.is_some();
        if running {
            self.shared.cancel_speech(true);
        } else {
            self.shared.speech_start();
        }
    }

    /// The spoken language: a code, or `None` to detect.
    pub fn set_spoken_language(&self, language: Option<String>) {
        let mut settings = self.shared.settings();
        if settings.speech_language != language {
            settings.speech_language = language;
            self.shared.update_settings(settings);
        }
    }

    /// "Translate into …" or "Stop translating".
    pub fn toggle_translation(&self) {
        let running = lock(&self.shared.inner).t_run.is_some();
        if running {
            self.shared.cancel_translate(true);
        } else {
            self.shared.translate_start();
        }
    }

    // ----- automatic translation

    /// The answer to `SpeechHost::auto_ask`: `never` is the "Don't ask again" box, `withdrawn` says the
    /// question was closed by `auto_withdraw` and not answered by the user.
    pub fn answer_auto(&self, id: u64, yes: bool, never: bool, withdrawn: bool) {
        self.shared.auto_answer(id, yes, never, withdrawn);
    }

    /// The user picked a subtitle track (or none) by hand. Call it before the choice is made.
    pub fn user_chose_subtitle(&self) {
        self.shared.auto_user_chose_subtitle();
    }

    /// The subtitle mode (automatic, always, never) changed.
    pub fn subtitle_mode_changed(&self) {
        self.shared.auto_subtitle_mode_changed();
    }

    /// The "translate automatically" switch of the settings was turned on or off.
    pub fn translate_auto_changed(&self, on: bool) {
        self.shared.auto_switched(on);
    }

    /// The translation engine (local or online) or the files it needs changed.
    pub fn translation_engine_changed(&self) {
        self.shared.auto_engine_changed();
    }

    /// The settings panel opened or closed: no question is asked over it.
    pub fn settings_open_changed(&self, open: bool) {
        self.shared.auto_settings_open(open);
    }

    // ----- questions and the settings rows

    /// The answer to a question the host was given.
    pub fn answer(&self, id: u64, yes: bool) {
        if let Some(question) = lock(&self.shared.questions).remove(&id) {
            question.answer(yes);
        }
    }

    /// Bytes the downloaded engines and models use.
    pub fn space_used(&self) -> u64 {
        catalog::space_used(&self.shared.dirs.models)
    }

    /// The folder of the downloaded engines and models.
    pub fn models_folder(&self) -> String {
        self.shared.dirs.models.to_string_lossy().into_owned()
    }

    /// The Delete button of the settings: refused while a run uses the models, else the host asks.
    pub fn delete_models(&self) {
        let (speech_phase, translate_phase) = {
            let inner = lock(&self.shared.inner);
            (inner.run.as_ref().map(|r| r.phase), inner.t_run.as_ref().map(|r| r.phase))
        };
        if logic::models_busy(speech_phase, translate_phase) {
            self.shared.host.message(SpeechMessage::DeleteBusy, SpeechSeverity::Warning);
            return;
        }
        // A run that only waits (for the playback, for the text) goes away with its server.
        self.shared.cancel_speech(false);
        self.shared.cancel_translate(false);
        if std::mem::replace(&mut lock(&self.shared.inner).deleting, true) {
            return;
        }
        self.shared.host.confirm_delete(logic::megabytes(self.space_used()));
    }

    /// The answer to `SpeechHost::confirm_delete`.
    pub fn answer_delete(&self, yes: bool) {
        let events = Arc::clone(&self.shared.events);
        if !yes {
            events.push(SpeechEvent::ModelsDeleted(None));
            return;
        }
        let root = self.shared.dirs.models.clone();
        let spawned = std::thread::Builder::new().name("lanterna-speech-delete".into()).spawn({
            let events = Arc::clone(&events);
            move || {
                let removed = catalog::remove_all(&root);
                if let Err(e) = &removed {
                    log::warn!("speech: cannot delete {}: {e}", root.display());
                }
                events.push(SpeechEvent::ModelsDeleted(Some(removed.is_ok())));
            }
        });
        if let Err(e) = spawned {
            log::warn!("speech: cannot start the deletion: {e}");
            events.push(SpeechEvent::ModelsDeleted(Some(false)));
        }
    }

    // ----- the online translation service

    pub fn online_services(&self) -> Vec<OnlineService> {
        service::SERVICES
            .iter()
            .map(|s| {
                let preset = Form::preset(s.id);
                OnlineService { id: s.id.to_string(), name: form::service_name(s.id), address: preset.address, model: preset.model }
            })
            .collect()
    }

    /// The saved service for the dialog, with its key read from the Keychain (blocks: call off the main thread).
    pub fn online_form(&self) -> OnlineForm {
        let settings = legacy::online();
        let mut initial = initial_form(&settings);
        if settings.service.is_some() {
            initial.key = keyring::load(&initial.service, &initial.address).unwrap_or_default();
        }
        OnlineForm { service: initial.service, address: initial.address, model: initial.model, key: initial.key }
    }

    /// The preset of a service (address and model) for the dialog when the service changes.
    pub fn online_preset(&self, service: String) -> OnlineForm {
        let preset = Form::preset(&service);
        OnlineForm { service: preset.service, address: preset.address, model: preset.model, key: String::new() }
    }

    /// The summary of the saved service for the settings row ("Not set up" or the service's name).
    pub fn online_summary(&self) -> String {
        form::service_summary(&legacy::online())
    }

    /// Whether a form can be tested and saved, and whether its key would travel in clear text.
    pub fn online_check(&self, form: OnlineForm) -> OnlineCheck {
        let f = Form { service: form.service, address: form.address, model: form.model, key: form.key };
        OnlineCheck { usable: f.is_usable(), key_in_clear: f.sends_key_in_clear() }
    }

    /// The service and address a key belongs to, as one string: equal strings share a key.
    pub fn online_pair(&self, form: OnlineForm) -> String {
        let (service, address) = Form { service: form.service, address: form.address, model: form.model, key: String::new() }.pair();
        format!("{service}@{address}")
    }

    /// Asks the service a short question to see that the form works. Blocks: call off the main thread.
    /// `Ok` is the text of the answer; `Err` the reason in words.
    pub fn test_online(&self, form: OnlineForm) -> Result<(), OnlineError> {
        let f = Form { service: form.service, address: form.address, model: form.model, key: form.key };
        if f.sends_key_in_clear() {
            return Err(crate::strings::text(crate::strings::Key::TranslationReasonAddress).to_string().into());
        }
        Ok(form::test_service(&f)?)
    }

    /// Saves the form: the key goes into the Keychain, then the service into the settings. Blocks: call off the main thread.
    pub fn save_online(&self, saved: OnlineForm) -> Result<(), OnlineError> {
        let f = Form { service: saved.service, address: saved.address, model: saved.model, key: saved.key };
        if !f.is_usable() {
            return Err(String::from("the form is not complete").into());
        }
        let settings = legacy::online();
        let old = settings.service.clone().map(|id| {
            let preset = service::find(&id).map(|p| p.address.to_string()).unwrap_or_default();
            (id, settings.address.clone().unwrap_or(preset))
        });
        let old = old.filter(|(id, address)| Form { service: id.clone(), address: address.clone(), ..Form::default() }.pair() != f.pair());
        let key = f.key.trim();
        let stored = if key.is_empty() { keyring::delete(&f.service, &f.address) } else { keyring::save(&f.service, &f.address, key) };
        stored?;
        if let Some((old_service, old_address)) = old
            && let Err(e) = keyring::delete(&old_service, &old_address)
        {
            log::warn!("translate: {e}");
        }
        legacy::update_online(|online| {
            online.service = Some(f.service.clone());
            online.address = Some(f.address.trim().to_string());
            online.model = Some(f.model.trim().to_string());
            // A service was just set up: it is the one to use.
            online.engine = TranslationEngine::Online;
        });
        self.shared.update_settings(self.shared.settings());
        lock(&self.shared.inner).setting_up = false;
        self.shared.host.settings_changed();
        self.shared.auto_setup_done(true);
        Ok(())
    }

    /// The dialog closed without saving.
    pub fn online_dialog_closed(&self) {
        lock(&self.shared.inner).setting_up = false;
        self.shared.auto_setup_done(false);
    }
}

impl Shared {
    fn settings(&self) -> lc::Settings {
        self.host.settings().into_core()
    }

    fn update_settings(&self, settings: lc::Settings) {
        self.host.update_settings(Settings::from(settings));
    }

    fn message(&self, message: SpeechMessage) {
        self.host.message(message, SpeechSeverity::Info);
    }

    fn error(&self, message: SpeechMessage) {
        self.host.message(message, SpeechSeverity::Error);
    }

    fn menu_changed(&self) {
        self.host.menu_changed();
    }

    // ----- the playback

    fn opening(&self) {
        speech::file_changed();
        self.auto_opening();
        self.cancel_speech(false);
        self.cancel_translate_keeping_follow();
        let mut inner = lock(&self.inner);
        if let Some(track) = inner.track.as_mut() {
            track.reset_swap();
        }
        if let Some(track) = inner.t_track.as_mut() {
            track.reset_swap();
        }
    }

    fn loaded(&self, media: SpeechMedia) {
        speech::file_changed();
        self.cancel_speech(false);
        self.cancel_translate_keeping_follow();
        {
            let mut inner = lock(&self.inner);
            let path = media.path.clone();
            if inner.track.as_ref().is_some_and(|t| t.path != path) {
                inner.language = None;
                inner.stream = None;
            }
            inner.pending = None;
            // The first audio track of a load is not a switch.
            inner.audio_id = None;
            inner.audio = None;
            inner.track = None;
            inner.local = logic::is_local_file(&path);
            let lookup = inner.run.is_none() && media.is_video && logic::has_audio(&lc_tracks(&media)) && inner.local;
            inner.check_for = lookup.then(|| path.clone());
            // The translation: the tracks of the earlier file are gone.
            if inner.t_track.as_ref().is_some_and(|t| t.path != path) {
                inner.t_target = None;
            }
            inner.t_track = None;
            if inner.follow.as_ref().is_some_and(|f| f.automatic || f.path != path) {
                inner.follow = None;
            }
            inner.media = Some(media);
        }
        self.auto_loaded();
        self.menu_changed();
        // No lookup yet: the state seen now may still be the one of the file before. The state that
        // follows the load carries its own path and audio track.
    }

    fn state_changed(&self) {
        let st = self.player.state();
        {
            let inner = lock(&self.inner);
            if inner.run.is_some() {
                self.position.store(st.position.to_bits(), Ordering::SeqCst);
            }
            if inner.t_run.is_some() {
                self.t_position.store(st.position.to_bits(), Ordering::SeqCst);
            }
        }
        let Some(aid) = st.audio_track else { return };
        let tracks = {
            let inner = lock(&self.inner);
            inner.media.as_ref().map(lc_tracks).unwrap_or_default()
        };
        // Called for every change of the playback state: the stream is looked up only when the audio
        // track changes, and again while the track list does not know the track yet.
        if lock(&self.inner).audio_id != Some(aid) && tracks.iter().any(|t| t.id == aid && t.kind == lc::TrackKind::Audio) {
            let now = logic::audio_stream_index(&tracks, Some(aid));
            let (left, switched) = {
                let mut inner = lock(&self.inner);
                inner.audio_id = Some(aid);
                let left = inner.audio;
                if let Some(now) = now {
                    inner.audio = Some(now);
                }
                (left, now)
            };
            if let (Some(left), Some(now)) = (left, switched)
                && left != now
            {
                self.audio_switched(left, now);
                return;
            }
        }
        // A pending cache lookup starts once the audio track is known.
        let (check, current) = {
            let inner = lock(&self.inner);
            let current = inner.media.as_ref().is_some_and(|m| st.path.as_deref() == Some(m.path.as_str()));
            (inner.check_for.is_some(), current)
        };
        if check && current {
            let Some(index) = logic::audio_stream_index(&tracks, Some(aid)) else { return };
            let path = {
                let mut inner = lock(&self.inner);
                let Some(path) = inner.check_for.take() else { return };
                if inner.media.as_ref().is_none_or(|m| m.path != path) {
                    return;
                }
                path
            };
            let spoken = self.settings().speech_language;
            let file = speech::file_session();
            let (events, dirs) = (Arc::clone(&self.events), self.dirs.clone());
            let spawned = std::thread::Builder::new().name("lanterna-speech-cache".into()).spawn(move || {
                worker::check_cache(&events, &dirs, Path::new(&path), &path, file, index, spoken.as_deref());
            });
            if let Err(e) = spawned {
                log::warn!("speech: cannot look for generated subtitles: {e}");
            }
        }
    }

    // ----- generation

    /// Subtitles can be generated for the loaded file: a local video with an audio stream of its own.
    fn can_generate(&self) -> bool {
        if self.host.cast_active() || catalog::whisper_runtime().is_none() {
            return false;
        }
        let st = self.player.state();
        let inner = lock(&self.inner);
        let Some(media) = inner.media.as_ref() else { return false };
        media.is_video
            && media.duration > 0.0
            && inner.local
            && logic::audio_stream_index(&lc_tracks(media), st.audio_track).is_some()
    }

    fn menu_state(&self) -> SpeechMenuState {
        let settings = self.settings();
        let target = logic::translation_target(&settings.subtitle_languages, &self.host.interface_language());
        let can_generate = self.can_generate();
        let cast = self.host.cast_active();
        let (selected, spoken) = self.translation_inputs();
        let inner = lock(&self.inner);
        let run = match inner.run.as_ref() {
            None => SpeechRunMenu::Idle,
            Some(r) => match r.phase {
                Phase::Downloading(_) => SpeechRunMenu::Downloading { percent: r.percent.into() },
                _ => SpeechRunMenu::Generating { percent: r.percent.into() },
            },
        };
        let translate_run = match inner.t_run.as_ref() {
            None => TranslateRunMenu::Idle,
            Some(r) if r.phase == TPhase::Downloading => TranslateRunMenu::Downloading { percent: r.percent.into() },
            Some(r) => TranslateRunMenu::Translating { percent: r.percent.into() },
        };
        let has_media = inner.media.is_some();
        drop(inner);
        let translate = if cast || !has_media {
            TranslateAvail::NoSubtitle
        } else {
            logic::translate_avail(selected.as_ref(), spoken.as_deref(), &target)
        };
        SpeechMenuState {
            run,
            language: settings.speech_language,
            can_generate,
            translate_run,
            translate_target: target,
            translate: translate.into(),
        }
    }

    fn speech_start(&self) {
        if !self.can_generate() {
            return;
        }
        if self.deleting_notice() {
            return;
        }
        let st = self.player.state();
        let (path, duration, audio_index) = {
            let inner = lock(&self.inner);
            let Some(media) = inner.media.as_ref() else { return };
            // The stream that plays, never another one: an external audio file cannot be recognized.
            let Some(index) = logic::audio_stream_index(&lc_tracks(media), st.audio_track) else { return };
            (media.path.clone(), media.duration, index)
        };
        let Some(ffmpeg) = self.ffmpeg.clone().filter(|p| p.is_file()) else {
            self.error(SpeechMessage::MissingFfmpeg);
            return;
        };
        let settings = self.settings();
        let handle = Handle::new();
        let (session, config) = {
            let mut inner = lock(&self.inner);
            let session = inner.next_session;
            inner.next_session += 1;
            self.position.store(st.position.to_bits(), Ordering::SeqCst);
            let feed_run = self.feed.started();
            (
                session,
                worker::Config {
                    session,
                    events: Arc::clone(&self.events),
                    media: PathBuf::from(&path),
                    duration,
                    audio_index,
                    ffmpeg,
                    dirs: self.dirs.clone(),
                    choice: settings.speech_model,
                    turbo_rtf: settings.speech_turbo_rtf,
                    language: settings.speech_language.clone(),
                    position: Arc::clone(&self.position),
                    stop: Arc::clone(&handle.stop),
                    slot: Arc::clone(&handle.slot),
                    feed: Arc::clone(&self.feed),
                    feed_run,
                },
            )
        };
        let feed_run = config.feed_run;
        if let Err(e) = worker::spawn(config) {
            log::warn!("speech: cannot start the thread: {e}");
            self.feed.ended(feed_run);
            self.error(SpeechMessage::Failed { fail: SpeechFail::Unknown });
            return;
        }
        lock(&self.inner).run = Some(Run { session, audio_index, phase: Phase::Preparing, percent: 0, handle });
        self.message(SpeechMessage::Starting);
        self.menu_changed();
    }

    /// Ends the run. `notice` shows that it was stopped.
    fn cancel_speech(&self, notice: bool) {
        let Some(run) = lock(&self.inner).run.take() else { return };
        run.handle.cancel();
        if notice {
            let message = if matches!(run.phase, Phase::Downloading(_)) { SpeechMessage::DownloadCancelled } else { SpeechMessage::Stopped };
            self.message(message);
        }
        self.menu_changed();
    }

    fn run_is(&self, session: u64) -> bool {
        lock(&self.inner).run.as_ref().is_some_and(|r| r.session == session)
    }

    fn deleting_notice(&self) -> bool {
        if !lock(&self.inner).deleting {
            return false;
        }
        self.host.message(SpeechMessage::DeleteBusy, SpeechSeverity::Warning);
        true
    }

    /// The viewer switched from the audio stream `left` to `now`. Generated subtitles that say what
    /// the audio said move to the new audio: the run starts again on it. Any other subtitles stay,
    /// and so does the run that makes them.
    fn audio_switched(&self, left: u32, now: u32) {
        let st = self.player.state();
        let (follows, running_on_now) = {
            let inner = lock(&self.inner);
            let Some(media) = inner.media.as_ref() else { return };
            let left_language = media
                .tracks
                .iter()
                .filter(|t| t.kind == crate::TrackKind::Audio && !t.external)
                .nth(left as usize)
                .and_then(|t| t.lang.clone());
            let shown_is_generated = inner.track.as_ref().and_then(|t| t.id).is_some_and(|id| Some(id) == st.subtitle_track);
            let (stream, language) = logic::generated_source(inner.run.as_ref().map(|r| r.audio_index), inner.stream, inner.language.as_deref());
            (
                logic::follows_audio(shown_is_generated, stream, language.as_deref(), left, left_language.as_deref()),
                inner.run.as_ref().is_some_and(|r| r.audio_index == now),
            )
        };
        if !follows || running_on_now || !self.can_generate() {
            return;
        }
        log::info!("speech: the generated subtitles follow the audio from stream {left} to {now}");
        self.cancel_speech(false);
        // What is saved for the new audio shows at once, also while the run gets its engine ready.
        {
            let mut inner = lock(&self.inner);
            inner.check_for = inner.media.as_ref().map(|m| m.path.clone());
        }
        self.speech_start();
        self.state_changed();
    }

    /// Adds the generated subtitles to the file as a track, or replaces the track after it grew.
    fn show_track(&self, srt: PathBuf, language: Option<String>, stream: Option<u32>, select: bool) {
        let title = self.host.track_title(false, language.clone());
        let Some(path) = lock(&self.inner).media.as_ref().map(|m| m.path.clone()) else { return };
        let mut remove: Vec<String> = Vec::new();
        let select = {
            let mut inner = lock(&self.inner);
            inner.pending = Some((language, stream));
            let select = select && !inner.track.as_ref().is_some_and(|t| t.path == path && t.loaded.is_some());
            if let Some(track) = inner.track.as_mut().filter(|t| t.path == path) {
                track.srt = srt.clone();
                if track.adding {
                    track.reload = true;
                    return;
                }
                remove.extend(track.loaded.iter().map(|p| p.to_string_lossy().into_owned()));
                track.adding = true;
                track.in_flight = Some(srt.clone());
            } else {
                inner.track = Some(TrackState {
                    path: path.clone(),
                    srt: srt.clone(),
                    in_flight: Some(srt.clone()),
                    adding: true,
                    ..TrackState::default()
                });
            }
            select
        };
        self.spawn_swap(remove, srt, title, select, None, move |file, id| {
            SpeechEvent::TrackAdded { path, file, id }
        });
    }

    /// Runs a track swap on a thread of its own (one at a time) and reports the answer as an event.
    fn spawn_swap(
        &self,
        mut remove: Vec<String>,
        srt: PathBuf,
        title: String,
        select: bool,
        takeover: Option<Arc<AtomicBool>>,
        answer: impl FnOnce(u64, Option<i64>) -> SpeechEvent + Send + 'static,
    ) {
        let Some(me) = lock(&self.me).clone().and_then(|w| w.upgrade()) else { return };
        let file_session = speech::file_session();
        let spawned = std::thread::Builder::new().name("lanterna-speech-swap".into()).spawn(move || {
            let _one_at_a_time = lock(&me.swap);
            if speech::file_session() != file_session {
                return;
            }
            let file = srt.to_string_lossy().into_owned();
            remove.push(file.clone());
            // A choice made by the user while this swap waited keeps the track from being selected.
            let select = select && !takeover.is_some_and(|flag| flag.load(Ordering::SeqCst));
            let added = swap_track(&me.player, &remove, &file, &title, select);
            let id = added.as_ref().ok().copied().flatten();
            if let Err(e) = &added {
                log::warn!("speech: cannot add the subtitles: {e}");
            }
            me.events.push(answer(file_session, id));
        });
        if let Err(e) = spawned {
            log::warn!("speech: cannot start the track swap: {e}");
        }
    }

    // ----- translation

    fn translation_inputs(&self) -> (Option<lc::Track>, Option<String>) {
        let st = self.player.state();
        let inner = lock(&self.inner);
        let selected = st.subtitle_track.and_then(|id| {
            inner.media.as_ref()?.tracks.iter().find(|t| t.kind == crate::TrackKind::Subtitle && t.id == id).map(lc_track)
        });
        let selected_is_translated = inner.t_track.as_ref().is_some_and(|t| t.id.is_some() && t.id == st.subtitle_track);
        let selected_is_generated = inner.track.as_ref().is_some_and(|t| t.id.is_some() && t.id == st.subtitle_track);
        let spoken = if selected_is_translated {
            inner.t_target.clone()
        } else if selected_is_generated {
            inner.language.clone()
        } else {
            selected.as_ref().and_then(|t| t.lang.clone())
        };
        (selected, spoken)
    }

    fn translation_target(&self) -> String {
        logic::translation_target(&self.settings().subtitle_languages, &self.host.interface_language())
    }

    fn translate_start(&self) {
        if self.host.cast_active() || lock(&self.inner).t_run.is_some() {
            return;
        }
        let target = self.translation_target();
        let (selected, spoken) = self.translation_inputs();
        if logic::translate_avail(selected.as_ref(), spoken.as_deref(), &target) != TranslateAvail::Ready {
            return;
        }
        // The generated track is followed as it grows; any other is read once. The tag that tells the
        // translations of a file apart is the cache entry of the generated text itself, so that another
        // spoken language or audio track makes another translation.
        let source = {
            let st = self.player.state();
            subtitle_source(&lock(&self.inner), &st)
        };
        if let Some(source) = source {
            self.translate_launch(target, source);
        }
    }

    /// Starts again on the generated text of `follow`, after the generation made more of it.
    fn translate_follow(&self, follow: Follow) {
        let current = lock(&self.inner).media.as_ref().is_some_and(|m| m.path == follow.path);
        if self.host.cast_active() || lock(&self.inner).t_run.is_some() || !current {
            return;
        }
        let target = lock(&self.inner).t_target.clone().unwrap_or_else(|| self.translation_target());
        if follow.automatic {
            let _gate = lock(&self.auto_gate);
            match self.auto_follow() {
                FollowAction::Retry => lock(&self.inner).follow = Some(follow),
                FollowAction::Start => self.auto_start(target, SubtitleSource::Generated(follow.key)),
                FollowAction::Drop => {}
            }
            self.sync_working();
        } else {
            self.translate_launch(target, SubtitleSource::Generated(follow.key));
        }
    }

    /// The generation added text: a translation that had caught up with it goes on.
    fn generation_grew(&self) {
        let (follow, key) = {
            let inner = lock(&self.inner);
            let key = inner
                .track
                .as_ref()
                .and_then(|t| t.loaded.as_ref().unwrap_or(&t.srt).file_stem().map(|s| s.to_string_lossy().into_owned()));
            (inner.follow.clone(), key)
        };
        let Some(follow) = follow else { return };
        if lock(&self.inner).t_run.is_none() && key.as_deref() == Some(follow.key.as_str()) {
            lock(&self.inner).follow = None;
            self.translate_follow(follow);
        }
    }

    /// The user asks for a translation: the question about automatic translation is moot, and the
    /// service is set up first when it has to be.
    fn translate_launch(&self, target: String, source: SubtitleSource) {
        self.auto_manual_start();
        let settings = legacy::online();
        if settings.engine == TranslationEngine::Online && configured_form(&settings).is_none() {
            self.setup_online();
            return;
        }
        self.translate_begin(target, source, false, true);
    }

    /// Starts a translation; the caller has already checked the engine. `silent`: the run must not ask
    /// anything (an automatic run that finds something missing ends instead). `announce`: shows the
    /// starting message; the automatic translation has its own indicator. Returns the session of the
    /// run if it is under way.
    fn translate_begin(&self, target: String, source: SubtitleSource, silent: bool, announce: bool) -> Option<u64> {
        if self.deleting_notice() {
            return None;
        }
        let settings = legacy::online();
        let engine = settings.engine;
        let online = configured_form(&settings);
        if engine == TranslationEngine::Online && online.is_none() {
            return None;
        }
        let setup_only = source == SubtitleSource::Setup;
        let (path, duration) = match lock(&self.inner).media.as_ref() {
            Some(media) => (media.path.clone(), media.duration),
            None if setup_only => (String::new(), 0.0),
            None => return None,
        };
        let ffmpeg = self.ffmpeg.clone().unwrap_or_default();
        let target_name = lang::english_name(&target)?;
        // The notice that the text goes online is asked once for each service and address.
        let ask_about = online
            .as_ref()
            .filter(|f| !service::is_local_address(&f.address) && !settings.notice.contains(&form::notice_id(f)))
            .map(|f| form::service_name(&f.service));
        let handle = Handle::new();
        let st = self.player.state();
        let (session, config) = {
            let mut inner = lock(&self.inner);
            let session = inner.t_next;
            inner.t_next += 1;
            self.t_position.store(st.position.to_bits(), Ordering::SeqCst);
            (
                session,
                translate::Config {
                    session,
                    silent,
                    setup_only,
                    events: Arc::clone(&self.events),
                    media: PathBuf::from(&path),
                    duration,
                    ffmpeg,
                    dirs: self.dirs.clone(),
                    engine,
                    online,
                    key_from_keyring: true,
                    ask_about,
                    source: Source::Generated { key: String::new() },
                    source_tag: String::new(),
                    target: target.clone(),
                    target_name: target_name.to_string(),
                    position: Arc::clone(&self.t_position),
                    stop: Arc::clone(&handle.stop),
                    slot: Arc::clone(&handle.slot),
                    feed: Arc::clone(&self.feed),
                },
            )
        };
        {
            let mut inner = lock(&self.inner);
            if !setup_only {
                inner.t_target = Some(target);
                inner.follow = None;
            }
            inner.t_run = Some(TRun {
                session,
                path,
                phase: TPhase::Preparing,
                percent: 0,
                handle,
                generated: match &source {
                    SubtitleSource::Generated(key) => Some(key.clone()),
                    _ => None,
                },
            });
        }
        if announce {
            self.message(SpeechMessage::TranslateStarting);
        }
        self.menu_changed();
        match source {
            SubtitleSource::Generated(key) => {
                self.translate_spawn(translate::Config { source: Source::Generated { key: key.clone() }, source_tag: key, ..config })
            }
            SubtitleSource::Track(id) => self.translate_resolve_source(config, id),
            SubtitleSource::Setup => self.translate_spawn(config),
        }
        lock(&self.inner).t_run.as_ref().filter(|r| r.session == session).map(|r| r.session)
    }

    /// An external or embedded track: ask the player which stream it is, then start.
    fn translate_resolve_source(&self, config: translate::Config, id: i64) {
        let session = config.session;
        let path = config.media.to_string_lossy().into_owned();
        let file_session = speech::file_session();
        lock(&self.inner).t_pending = Some(config);
        let Some(me) = lock(&self.me).clone().and_then(|w| w.upgrade()) else { return };
        let spawned = std::thread::Builder::new().name("lanterna-translate-source".into()).spawn(move || {
            let found = if speech::file_session() != file_session || me.player.mpv_property("path").ok().as_deref() != Some(path.as_str()) {
                Err("the file changed".to_string())
            } else {
                resolve_track_source(&me.player, id)
            };
            me.events.push(SpeechEvent::Translate(TranslateEvent::Source { session, file: file_session, source: found }));
        });
        if let Err(e) = spawned {
            log::warn!("translate: cannot start the source lookup: {e}");
        }
    }

    fn translate_spawn(&self, config: translate::Config) {
        let session = config.session;
        if let Err(e) = translate::spawn(config) {
            log::warn!("translate: cannot start the thread: {e}");
            lock(&self.inner).t_run = None;
            self.auto_finished(session, TOutcome::Failed(TFail::Unknown), false);
            self.error(SpeechMessage::TranslateUnknown);
            self.menu_changed();
        }
    }

    fn cancel_translate(&self, notice: bool) {
        let run = {
            let mut inner = lock(&self.inner);
            inner.t_pending = None;
            inner.follow = None;
            inner.t_run.take()
        };
        let Some(run) = run else { return };
        run.handle.cancel();
        // Stopping a translation by hand is a choice about the subtitles of this file.
        if notice && lock(&self.inner).media.as_ref().is_some_and(|m| m.path == run.path) {
            self.auto_user_choice(true);
        }
        self.auto_finished(run.session, TOutcome::Cancelled, notice);
        if notice {
            let message = if run.phase == TPhase::Downloading { SpeechMessage::DownloadCancelled } else { SpeechMessage::TranslateStopped };
            self.message(message);
        }
        self.menu_changed();
        self.sync_working();
    }

    /// Ends the run for a file that is being opened or loaded; a translation waiting for the
    /// generated text to grow stays (it only goes on for the same file).
    fn cancel_translate_keeping_follow(&self) {
        let follow = lock(&self.inner).follow.take();
        self.cancel_translate(false);
        lock(&self.inner).follow = follow;
    }

    fn t_run_is(&self, session: u64) -> bool {
        lock(&self.inner).t_run.as_ref().is_some_and(|r| r.session == session)
    }

    fn setup_online(&self) {
        if std::mem::replace(&mut lock(&self.inner).setting_up, true) {
            return;
        }
        self.host.setup_online();
    }

    fn translate_show_track(&self, srt: PathBuf, select: bool) {
        let Some(path) = lock(&self.inner).media.as_ref().map(|m| m.path.clone()) else { return };
        let mut remove: Vec<String> = Vec::new();
        let (title, select) = {
            let mut inner = lock(&self.inner);
            let select = select && !inner.t_track.as_ref().is_some_and(|t| t.path == path && t.loaded.is_some());
            if let Some(track) = inner.t_track.as_mut().filter(|t| t.path == path) {
                track.srt = srt.clone();
                if track.adding {
                    track.reload = true;
                    return;
                }
                remove.extend(track.loaded.iter().map(|p| p.to_string_lossy().into_owned()));
                track.adding = true;
                track.in_flight = Some(srt.clone());
            } else {
                inner.t_track = Some(TrackState {
                    path: path.clone(),
                    srt: srt.clone(),
                    in_flight: Some(srt.clone()),
                    adding: true,
                    ..TrackState::default()
                });
            }
            (self.host.track_title(true, inner.t_target.clone()), select)
        };
        let takeover = {
            let inner = lock(&self.inner);
            let automatic_or_none = match inner.t_run.as_ref() {
                None => true,
                Some(run) => inner.auto.session == Some(run.session),
            };
            (select && automatic_or_none).then(|| Arc::clone(&inner.auto.took_over))
        };
        self.spawn_swap(remove, srt, title, select, takeover, move |file, id| {
            SpeechEvent::Translate(TranslateEvent::TrackAdded { path, file, id })
        });
    }

    // ----- events of the worker threads

    fn on_event(&self, event: SpeechEvent) {
        match event {
            SpeechEvent::Phase { session, phase } if self.run_is(session) => {
                let announce = {
                    let mut inner = lock(&self.inner);
                    let Some(run) = inner.run.as_mut() else { return };
                    let was_generating = matches!(run.phase, Phase::Generating | Phase::Waiting);
                    run.phase = phase;
                    if matches!(phase, Phase::Preparing | Phase::Downloading(_)) || (phase == Phase::Generating && !was_generating && run.percent == 100) {
                        run.percent = 0;
                    }
                    phase == Phase::Generating && !was_generating
                };
                if announce {
                    self.message(SpeechMessage::Starting);
                }
                self.menu_changed();
            }
            SpeechEvent::Progress { session, percent } if self.run_is(session) => {
                let phase = lock(&self.inner).run.as_mut().map(|run| {
                    run.percent = percent;
                    run.phase
                });
                if let Some(Phase::Downloading(part)) = phase {
                    let percent = percent.into();
                    self.message(if part == Part::Engine {
                        SpeechMessage::DownloadingEngine { percent }
                    } else {
                        SpeechMessage::DownloadingModel { percent }
                    });
                }
                self.menu_changed();
            }
            SpeechEvent::Track { session, srt, language } if self.run_is(session) => {
                let stream = lock(&self.inner).run.as_ref().map(|r| r.audio_index);
                self.show_track(srt, language, stream, true);
                // A translation that had caught up with this text goes on.
                self.generation_grew();
                self.auto_check();
            }
            SpeechEvent::Measured { session, rtf } if self.run_is(session) => {
                log::info!("speech: the turbo model runs at {rtf:.1}x real time");
                let mut settings = self.settings();
                settings.speech_turbo_rtf = Some((rtf * 10.0).round() / 10.0);
                self.update_settings(settings);
            }
            SpeechEvent::Finished { session, outcome } if self.run_is(session) => {
                lock(&self.inner).run = None;
                match outcome {
                    Outcome::Complete => self.message(SpeechMessage::Done),
                    Outcome::Failed(fail) => self.error(SpeechMessage::Failed { fail: fail.into() }),
                    Outcome::Cancelled | Outcome::Declined => {}
                }
                self.menu_changed();
            }
            SpeechEvent::Ask { session, question } => {
                let current = if question.translation { self.t_run_is(session) } else { self.run_is(session) };
                if current {
                    let id = self.next_question.fetch_add(1, Ordering::SeqCst);
                    let (answers, text, link) = (question.kind.into(), question.text.clone(), question.link.clone());
                    lock(&self.questions).insert(id, question);
                    self.host.ask(id, answers, text, link);
                } else {
                    question.answer(false);
                }
            }
            SpeechEvent::Translate(event) => {
                // The decisions of the automatic translation read the state and then act on it: one at a time.
                let _gate = lock(&self.auto_gate);
                self.on_translate_event(event);
                self.sync_working();
            }
            // A late answer for an earlier load (of another file, or of this one before a reload).
            SpeechEvent::Cached { file, .. } if file != speech::file_session() => {}
            SpeechEvent::Cached { path, srt, language, audio_index, spoken, .. } => {
                let current = lock(&self.inner).media.as_ref().is_some_and(|m| m.path == path);
                if current && !self.cache_lookup_is_current(&path, audio_index, &spoken) {
                    // The audio track or the spoken language changed while the lookup ran: look again.
                    lock(&self.inner).check_for = Some(path);
                    self.state_changed();
                } else if let Some(srt) = srt.filter(|_| current) {
                    let show = {
                        let inner = lock(&self.inner);
                        logic::shows_cached(inner.run.as_ref().map(|r| r.audio_index), inner.stream, audio_index)
                    };
                    if show {
                        let select = self.player.state().subtitle_track.is_none() && self.settings().subtitle_mode != lc::SubtitleMode::Off;
                        self.show_track(srt, language, Some(audio_index), select);
                        self.auto_check();
                    }
                }
            }
            SpeechEvent::TrackAdded { file, .. } if file != speech::file_session() => {}
            SpeechEvent::TrackAdded { path, id, .. } => {
                let again = {
                    let mut inner = lock(&self.inner);
                    let mut again = false;
                    let mut confirm = false;
                    if let Some(track) = inner.track.as_mut().filter(|t| t.path == path) {
                        track.adding = false;
                        track.id = id;
                        let added = track.in_flight.take();
                        if id.is_some() {
                            track.loaded = added;
                        }
                        again = std::mem::take(&mut track.reload) && id.is_some();
                        confirm = id.is_some() && !again;
                    } else {
                        // no track of this file
                    }
                    if confirm {
                        if let Some((language, stream)) = inner.pending.take() {
                            inner.language = language;
                            inner.stream = stream;
                        }
                    } else if id.is_none() {
                        inner.pending = None;
                    }
                    again.then(|| {
                        let (language, stream) = inner.pending.clone().unwrap_or_else(|| (inner.language.clone(), inner.stream));
                        inner.track.as_ref().map(|t| (t.srt.clone(), language, stream))
                    })
                };
                if let Some(Some((srt, language, stream))) = again {
                    self.show_track(srt, language, stream, false);
                }
                self.menu_changed();
                self.auto_check();
            }
            SpeechEvent::ModelsDeleted(result) => {
                lock(&self.inner).deleting = false;
                self.auto_engine_changed();
                match result {
                    Some(true) => self.message(SpeechMessage::Deleted),
                    Some(false) => self.error(SpeechMessage::DeleteFailed),
                    None => {}
                }
                self.host.settings_changed();
            }
            // Events of a run that is over.
            _ => {}
        }
    }

    fn cache_lookup_is_current(&self, path: &str, audio_index: u32, spoken: &Option<String>) -> bool {
        let st = self.player.state();
        let tracks = lock(&self.inner).media.as_ref().map(lc_tracks).unwrap_or_default();
        st.path.as_deref() == Some(path)
            && logic::audio_stream_index(&tracks, st.audio_track) == Some(audio_index)
            && self.settings().speech_language == *spoken
    }

    fn on_translate_event(&self, event: TranslateEvent) {
        match event {
            TranslateEvent::Source { session, file, source } if self.t_run_is(session) => {
                if file != speech::file_session() {
                    self.cancel_translate(false);
                    return;
                }
                let pending = lock(&self.inner).t_pending.take().filter(|c| c.session == session);
                match (source, pending) {
                    (Ok((source, tag)), Some(config)) => {
                        self.translate_spawn(translate::Config { source: Source::Track(source), source_tag: tag, ..config })
                    }
                    (Err(why), _) => {
                        log::warn!("translate: {why}");
                        lock(&self.inner).t_run = None;
                        self.auto_finished(session, TOutcome::Failed(TFail::Source), false);
                        self.error(SpeechMessage::TranslateSourceFailed);
                        self.menu_changed();
                    }
                    _ => {}
                }
            }
            TranslateEvent::Phase { session, phase } if self.t_run_is(session) => {
                if let Some(run) = lock(&self.inner).t_run.as_mut() {
                    if phase == TPhase::Preparing || phase == TPhase::Downloading {
                        run.percent = 0;
                    }
                    let downloaded = run.phase == TPhase::Downloading && phase != TPhase::Downloading;
                    run.phase = phase;
                    if downloaded {
                        self.auto_downloaded();
                    }
                }
                self.auto_phase(session, phase);
                self.menu_changed();
            }
            TranslateEvent::Progress { session, percent } if self.t_run_is(session) => {
                let phase = lock(&self.inner).t_run.as_mut().map(|run| {
                    run.percent = percent;
                    run.phase
                });
                if phase == Some(TPhase::Downloading) {
                    self.message(SpeechMessage::TranslateDownloading { percent: percent.into() });
                }
                self.menu_changed();
            }
            TranslateEvent::Track { session, srt } if self.t_run_is(session) => {
                let select = self.auto_track_produced(session);
                self.translate_show_track(srt, select);
            }
            TranslateEvent::NoticeAccepted { session, notice } if self.t_run_is(session) => {
                if !legacy::online().notice.contains(&notice) {
                    legacy::update_online(|online| online.notice.push(notice));
                    self.update_settings(self.settings());
                }
            }
            TranslateEvent::Finished { session, outcome } if self.t_run_is(session) => {
                let automatic = lock(&self.inner).auto.session == Some(session);
                let setup_only = self.auto_finished(session, outcome, false);
                let run = lock(&self.inner).t_run.take();
                let generated = run.and_then(|r| r.generated.map(|key| Follow { automatic, path: r.path, key }));
                match outcome {
                    TOutcome::Complete if setup_only => self.check(),
                    TOutcome::Complete => self.message(SpeechMessage::TranslateDone),
                    // Caught up with generated text that is not growing: starts again when it does.
                    TOutcome::UpTo => lock(&self.inner).follow = generated,
                    TOutcome::Failed(fail) => self.error(failure_message(fail)),
                    TOutcome::Cancelled | TOutcome::Declined => {}
                }
                self.menu_changed();
            }
            TranslateEvent::TrackAdded { file, .. } if file != speech::file_session() => {}
            TranslateEvent::TrackAdded { path, id, .. } => {
                let again = {
                    let mut inner = lock(&self.inner);
                    match inner.t_track.as_mut().filter(|t| t.path == path) {
                        Some(track) => {
                            track.adding = false;
                            track.id = id;
                            let added = track.in_flight.take();
                            if id.is_some() {
                                track.loaded = added;
                            }
                            (std::mem::take(&mut track.reload) && id.is_some()).then(|| track.srt.clone())
                        }
                        None => None,
                    }
                };
                if let Some(srt) = again {
                    self.translate_show_track(srt, false);
                }
                self.auto_track_added(id);
                self.menu_changed();
                self.check();
            }
            TranslateEvent::Readiness { request, missing } => self.auto_readiness(request, missing),
            TranslateEvent::Covered { session, ranges } => self.auto_covered(session, ranges),
            TranslateEvent::Cached { request, path, target, srt, complete } => {
                self.auto_cached(request, path, target, srt, complete)
            }
            _ => {}
        }
    }
}
