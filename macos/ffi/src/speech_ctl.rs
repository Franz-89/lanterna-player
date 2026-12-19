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
mod events;
mod generation;
mod hardware;
mod playback;
mod translation;
mod types;

pub use hardware::*;
pub use types::*;

use crate::speech::auto::FollowAction;
use lanterna_core::speech::coord::Feed;
use auto_flow::{AutoState, SubtitleSource};
use crate::speech::logic::{self, TranslateAvail};
use crate::speech::models;
use crate::speech::translate::{self, Source};
use crate::speech::worker::{self, Handle};
use crate::speech::{
    self, AskKind, Dirs, Events, Fail, Outcome, Part, Phase, Question, SpeechEvent, TFail, TOutcome, TPhase,
    TranslateEvent,
};
use crate::{Player, Settings, Track};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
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

fn failure_message(fail: TFail) -> SpeechMessage {
    match fail {
        TFail::Service(f) => SpeechMessage::TranslateFailed { reason: translate::failure_text(f) },
        TFail::Download(f) => SpeechMessage::TranslateDownloadFailed { fail: f.into() },
        TFail::Engine => SpeechMessage::TranslateEngineFailed,
        TFail::Source => SpeechMessage::TranslateSourceFailed,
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

    /// The translation model setting or the files it needs changed.
    pub fn translation_choice_changed(&self) {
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
}
