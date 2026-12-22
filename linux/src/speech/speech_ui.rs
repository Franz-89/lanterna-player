//! Generated subtitles on the window side: the menu entry, the run (its thread lives in
//! `speech/`), the track in mpv and the settings rows. Everything here is quick; the recognizer and
//! the downloads run on their own threads and only send events.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gtk::glib;
use lanterna_core::media::address;
use lanterna_core::speech::catalog;
use lanterna_core::{MediaInfo, SubtitleMode, TrackKind};

use crate::app::state::{Inner, alive};
use crate::dialogs::confirm;
use crate::dialogs::confirm::Buttons;
use crate::i18n;
use crate::i18n::Key;
use crate::menus::{SpeechMenu, SpeechRun};
use crate::speech::logic;
use crate::speech::platform::{GenerationConfig, Handle, LinuxPlatform};
use crate::speech::{self, Dirs, Events, Fail, Outcome, Part, Phase, SpeechEvent};
use crate::theme;
use lanterna_core::speech::coord::Feed;
use lanterna_core::speech::worker;

mod models;
mod run;
mod state;

/// A run in progress.
struct Run {
    session: u64,
    audio_index: u32,
    phase: Phase,
    percent: u8,
    handle: Handle,
}

/// The generated subtitle track of the loaded file.
struct GenTrack {
    path: String,
    /// The SRT the track should show.
    srt: PathBuf,
    /// The SRT that was added to the player last (it differs from `srt` when the entry changed).
    loaded: Option<PathBuf>,
    /// The SRT that the swap on its way is adding.
    in_flight: Option<PathBuf>,
    /// The id mpv gave it, once added.
    id: Option<i64>,
    /// A swap is on its way.
    adding: bool,
    /// The file grew while it was being added: reload once the id is known.
    reload: bool,
}

impl GenTrack {
    /// Forgets the swap on its way: its answer is discarded once the file changed.
    fn reset_swap(&mut self) {
        self.adding = false;
        self.reload = false;
        self.in_flight = None;
    }
}

pub(crate) struct SpeechUi {
    pub dirs: Dirs,
    /// What the threads of the feature report.
    pub events: Arc<Events>,
    run: Option<Run>,
    next_session: u64,
    /// The playback position (`f64` bits) that the recognizer reads.
    position: Arc<AtomicU64>,
    track: Option<GenTrack>,
    /// The language of the generated track, for its title.
    language: Option<String>,
    /// The audio stream the generated track was made from.
    stream: Option<u32>,
    /// The language and stream of the entry on its way into the player: they become `language`
    /// and `stream` once mpv has the track.
    pending: Option<(Option<String>, Option<u32>)>,
    /// The audio track (mpv id) last looked at, once the track list knows it.
    audio_id: Option<i64>,
    /// The audio stream of the file last played: a change to another one is the viewer switching
    /// audio (an external audio file in between does not count).
    audio: Option<u32>,
    /// The file whose cache is looked up as soon as its audio track is known.
    check_for: Option<String>,
    /// The delete dialog is open, or the deletion runs.
    deleting: bool,
    /// The loaded file is on a disk (decided once per load, from its spelling).
    local: bool,
    /// Tells the translations that follow the generated text when it grows.
    pub feed: Arc<Feed>,
    /// The user was told that subtitles cannot be saved next to the video (once per session).
    save_refusal_told: bool,
}

impl SpeechUi {
    /// The generated track is about to show the cache entry whose language is `language`, made
    /// from the audio stream `stream`: the title of the track, and the language and stream it will
    /// have once mpv has it ([`Self::confirm_entry`]). Each audio track (and each forced language)
    /// has its own entry, so an entry not detected yet has no language: the one of the entry shown
    /// before is not carried over.
    fn shown_entry(&mut self, language: Option<String>, stream: Option<u32>) -> String {
        let title = track_title(language.as_deref());
        self.pending = Some((language, stream));
        title
    }

    /// mpv has the track of the entry given last to [`Self::shown_entry`]: it is the one shown.
    fn confirm_entry(&mut self) {
        if let Some((language, stream)) = self.pending.take() {
            self.language = language;
            self.stream = stream;
        }
    }

    pub(crate) fn new(dirs: Dirs) -> SpeechUi {
        SpeechUi {
            dirs,
            events: Events::new(),
            run: None,
            next_session: 1,
            position: Arc::new(AtomicU64::new(0f64.to_bits())),
            track: None,
            language: None,
            stream: None,
            pending: None,
            audio_id: None,
            audio: None,
            check_for: None,
            deleting: false,
            save_refusal_told: false,
            local: false,
            feed: Arc::new(Feed::default()),
        }
    }
}

type Sink = Rc<dyn Fn(SpeechEvent)>;

thread_local! {
    /// What the main thread does with an event of the feature.
    static SINK: RefCell<Option<Sink>> = const { RefCell::new(None) };
}

/// Hands the queued events to the sink (main thread).
fn deliver(events: &Events) {
    let queued = events.take();
    let Some(sink) = SINK.with(|s| s.borrow().clone()) else {
        return;
    };
    for event in queued {
        sink(event);
    }
}

/// Text of the on-screen message for each way a run can fail.
fn failure_key(fail: Fail) -> Key {
    match fail {
        Fail::Network => Key::SpeechErrorNetwork,
        Fail::Corrupt => Key::SpeechErrorCorrupt,
        Fail::Disk => Key::SpeechErrorDisk,
        Fail::Extract => Key::SpeechErrorExtract,
        Fail::Unavailable => Key::SpeechErrorUnavailable,
        Fail::Engine => Key::SpeechErrorEngine,
        Fail::MissingFfmpeg => Key::SpeechErrorFfmpeg,
        Fail::Unknown => Key::SpeechErrorUnknown,
    }
}

/// The on-screen text of a download in progress.
fn download_text(part: Part, percent: u8) -> String {
    let key = if part == Part::Engine {
        Key::OsdSpeechDownloadingEngine
    } else {
        Key::OsdSpeechDownloadingModel
    };
    i18n::text_with(key, &[("percent", &percent.to_string())])
}

/// The track title: `Generated (Italian)`, or `Generated` when the language is not known.
pub(super) fn track_title(language: Option<&str>) -> String {
    match language.filter(|l| !l.is_empty()) {
        Some(code) => {
            let name =
                i18n::language_name(code).map_or_else(|| code.to_uppercase(), str::to_string);
            i18n::text_with(Key::SpeechTrackTitle, &[("language", &name)])
        }
        None => i18n::text(Key::SpeechTrackTitleUnknown).to_string(),
    }
}

impl Inner {
    /// Connects the events of the feature to the window (main thread, once).
    pub(crate) fn install_speech(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        SINK.with(|s| {
            *s.borrow_mut() = Some(Rc::new(move |event| {
                alive(&weak, |i| i.on_speech_event(event))
            }))
        });
        let events = Arc::clone(&self.speech.borrow().events);
        let listening = Arc::downgrade(&events);
        events.set_waker(move || {
            if let Some(events) = listening.upgrade() {
                glib::idle_add_once(move || deliver(&events));
            }
        });
    }

    /// A swap of the generated track is on its way.
    pub(super) fn speech_adding_track(&self) -> bool {
        self.speech
            .borrow()
            .track
            .as_ref()
            .is_some_and(|t| t.adding)
    }

    /// A question of the generation may be on screen (or about to be), or the models are being deleted.
    pub(super) fn speech_may_be_asking(&self) -> bool {
        let speech = self.speech.borrow();
        speech.deleting
            || speech
                .run
                .as_ref()
                .is_some_and(|r| r.phase == Phase::Preparing)
    }

    /// The id mpv gave the generated track, once it is added.
    pub(super) fn speech_track_id(&self) -> Option<i64> {
        self.speech.borrow().track.as_ref().and_then(|t| t.id)
    }

    /// The language whisper detected for the generated track.
    pub(super) fn speech_language(&self) -> Option<String> {
        self.speech.borrow().language.clone()
    }

    /// The cache entry of the generated track: its file name without the extension. The entry mpv
    /// shows, not one still on its way in.
    pub(super) fn speech_track_key(&self) -> Option<String> {
        self.speech
            .borrow()
            .track
            .as_ref()
            .and_then(|t| t.loaded.as_ref().unwrap_or(&t.srt).file_stem())
            .map(|s| s.to_string_lossy().into_owned())
    }

    fn speech_run_is(&self, session: u64) -> bool {
        self.speech
            .borrow()
            .run
            .as_ref()
            .is_some_and(|r| r.session == session)
    }

    /// Subtitles can be generated for the loaded file: a local video with an audio stream of its
    /// own, and the TV is not playing it.
    fn can_generate_subtitles(&self) -> bool {
        let Some(info) = self.controller.media() else {
            return false;
        };
        let (wanted, loading, speech) = {
            let s = self.s.borrow();
            (s.wanted, s.loading > 0, s.profile.speech)
        };
        wanted
            && !loading
            && speech
            && !self.cast_active()
            && info.duration > 0.0
            && logic::audio_stream_index(
                &self.controller.tracks(),
                self.controller.state().audio_track,
            )
            .is_some()
            && self.speech.borrow().local
    }

    pub(crate) fn speech_menu_state(&self) -> (SpeechMenu, bool) {
        let run = match self.speech.borrow().run.as_ref() {
            None => SpeechRun::Idle,
            Some(r) => match r.phase {
                Phase::Downloading(_) => SpeechRun::Downloading(r.percent),
                Phase::Preparing | Phase::Generating | Phase::Waiting => {
                    SpeechRun::Generating(r.percent)
                }
            },
        };
        (
            SpeechMenu {
                run,
                language: self.controller.settings().speech_language,
            },
            self.can_generate_subtitles(),
        )
    }

    /// Whether the finished subtitles of `media` are saved next to it: the setting `wanted`, unless
    /// the folder cannot be written (a Flatpak sees the user's folders read-only). Saying so is
    /// done once, as the file would not appear and nothing else would tell.
    pub(crate) fn save_next_to_video(
        self: &Rc<Self>,
        media: &Path,
        wanted: bool,
        tell: bool,
    ) -> bool {
        if !wanted {
            return false;
        }
        // An address has no folder, and a path whose folder is not there is not judged either.
        let Some(folder) = media
            .parent()
            .filter(|d| address::from_path(media).is_none() && d.is_dir())
        else {
            return true;
        };
        let writable = crate::platform::sandbox::folder_is_writable(folder);
        if !writable
            && tell
            && !std::mem::replace(&mut self.speech.borrow_mut().save_refusal_told, true)
        {
            self.osd_warning(|| i18n::text(Key::OsdSubtitlesNotSaved).to_string());
        }
        writable
    }

    /// The menu entry: start, or stop what runs.
    pub(crate) fn speech_toggle(self: &Rc<Self>) {
        if self.speech.borrow().run.is_some() {
            self.speech_cancel(true);
        } else {
            self.speech_start();
        }
    }

    pub(crate) fn speech_set_language(self: &Rc<Self>, language: Option<String>) {
        let mut settings = self.controller.settings();
        if settings.speech_language != language {
            settings.speech_language = language;
            self.controller.update_settings(settings);
        }
    }

    pub(super) fn on_speech_event(self: &Rc<Self>, event: SpeechEvent) {
        match event {
            SpeechEvent::Phase { session, phase } if self.speech_run_is(session) => {
                let announce = {
                    let mut speech = self.speech.borrow_mut();
                    let Some(run) = speech.run.as_mut() else {
                        return;
                    };
                    let was_generating = matches!(run.phase, Phase::Generating | Phase::Waiting);
                    run.phase = phase;
                    if matches!(phase, Phase::Preparing | Phase::Downloading(_))
                        || (phase == Phase::Generating && !was_generating && run.percent == 100)
                    {
                        run.percent = 0;
                    }
                    phase == Phase::Generating && !was_generating
                };
                if announce {
                    self.osd(
                        || i18n::text(Key::OsdSpeechStarting).to_string(),
                        theme::OSD_HOLD,
                    );
                }
            }
            SpeechEvent::Progress { session, percent } if self.speech_run_is(session) => {
                let phase = self.speech.borrow_mut().run.as_mut().map(|run| {
                    run.percent = percent;
                    run.phase
                });
                if let Some(Phase::Downloading(part)) = phase {
                    self.osd(move || download_text(part, percent), theme::OSD_HOLD);
                }
            }
            SpeechEvent::Track {
                session,
                srt,
                language,
            } if self.speech_run_is(session) => {
                let stream = self.speech.borrow().run.as_ref().map(|r| r.audio_index);
                self.speech_show_track(srt, language, stream, true);
                // A translation that had caught up with this text goes on.
                self.translate_generation_grew();
            }
            SpeechEvent::Measured { session, rtf } if self.speech_run_is(session) => {
                log::info!("speech: the turbo model runs at {rtf:.1}x real time");
                let mut settings = self.controller.settings();
                settings.speech_turbo_rtf = Some((rtf * 10.0).round() / 10.0);
                self.controller.update_settings(settings);
            }
            SpeechEvent::Finished { session, outcome } if self.speech_run_is(session) => {
                self.speech.borrow_mut().run = None;
                match outcome {
                    Outcome::Complete => self.osd(
                        || i18n::text(Key::OsdSpeechDone).to_string(),
                        theme::OSD_HOLD,
                    ),
                    Outcome::Failed(fail) => {
                        self.osd_error(move || i18n::text(failure_key(fail)).to_string())
                    }
                    Outcome::Cancelled | Outcome::Declined => {}
                }
            }
            SpeechEvent::Ask { session, question } if question.translation => {
                self.translate_ask(session, question)
            }
            SpeechEvent::Translate(event) => self.on_translate_event(event),
            SpeechEvent::Ask { session, question } => {
                if self.speech_run_is(session) {
                    let text = question.text.clone();
                    confirm::ask(&self.window, &text, Buttons::Download, move |yes| {
                        question.answer(yes)
                    });
                } else {
                    question.answer(false);
                }
            }
            // A late answer for an earlier load (of another file, or of this one before a reload).
            SpeechEvent::Cached { file, .. } if file != speech::file_session() => {}
            SpeechEvent::Cached {
                path,
                srt,
                language,
                audio_index,
                spoken,
                ..
            } => {
                let current = self.controller.media().is_some_and(|i| i.path == path);
                if current && !self.cache_lookup_is_current(&path, audio_index, &spoken) {
                    // The audio track or the spoken language changed while the lookup ran: look again.
                    self.speech.borrow_mut().check_for = Some(path);
                    self.speech_state();
                } else if let Some(srt) = srt.filter(|_| current) {
                    // Shown when nothing generates, or when the run that moved to this audio has
                    // not shown its text yet.
                    let show = {
                        let speech = self.speech.borrow();
                        logic::shows_cached(
                            speech.run.as_ref().map(|r| r.audio_index),
                            speech.stream,
                            audio_index,
                        )
                    };
                    if show {
                        let select = self.controller.state().subtitle_track.is_none()
                            && self.controller.settings().subtitle_mode != SubtitleMode::Off;
                        self.speech_show_track(srt, language, Some(audio_index), select);
                    }
                }
            }
            // A late answer for a file that is not the loaded one any more.
            SpeechEvent::TrackAdded { file, .. } if file != speech::file_session() => {}
            SpeechEvent::TrackAdded { path, id, .. } => {
                let again = {
                    let mut speech = self.speech.borrow_mut();
                    match speech.track.as_mut().filter(|t| t.path == path) {
                        Some(track) => {
                            track.adding = false;
                            track.id = id;
                            let added = track.in_flight.take();
                            if id.is_some() {
                                track.loaded = added;
                            }
                            let again = std::mem::take(&mut track.reload) && id.is_some();
                            if id.is_some() && !again {
                                speech.confirm_entry();
                            } else if id.is_none() {
                                // The swap failed: the entry shown is still the one before.
                                speech.pending = None;
                            }
                            again
                        }
                        None => false,
                    }
                };
                // The file grew while the track was being replaced: the newest entry goes in.
                let again = again.then(|| {
                    let speech = self.speech.borrow();
                    let (language, stream) = speech
                        .pending
                        .clone()
                        .unwrap_or_else(|| (speech.language.clone(), speech.stream));
                    speech
                        .track
                        .as_ref()
                        .map(|t| (t.srt.clone(), language, stream))
                });
                if let Some(Some((srt, language, stream))) = again {
                    self.speech_show_track(srt, language, stream, false);
                }
            }
            SpeechEvent::ModelsDeleted(result) => {
                self.speech.borrow_mut().deleting = false;
                match result {
                    Some(true) => self.osd(
                        || i18n::text(Key::OsdSpeechDeleted).to_string(),
                        theme::OSD_HOLD,
                    ),
                    Some(false) => {
                        self.osd_error(|| i18n::text(Key::OsdSpeechDeleteFailed).to_string())
                    }
                    None => {}
                }
                self.refresh_settings_rows();
            }
            // Events of a run that is over.
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
