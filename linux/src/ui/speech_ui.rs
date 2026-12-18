//! Generated subtitles on the window side: the menu entry, the run (its thread lives in
//! `speech/`), the track in mpv and the settings rows. Everything here is quick; the recognizer and
//! the downloads run on their own threads and only send events.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gtk::glib;
use lanterna_core::speech::catalog;
use lanterna_core::{MediaInfo, Player, Result as CoreResult, SubtitleMode};

use super::confirm::{self, Buttons};
use super::{Inner, alive};
use crate::menu::{SpeechMenu, SpeechRun};
use crate::speech::coord::Feed;
use crate::speech::logic;
use crate::speech::worker::{self, Handle};
use crate::speech::{self, Dirs, Events, Fail, Outcome, Part, Phase, SpeechEvent};
use crate::strings::{self, Key};
use crate::theme;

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

pub(super) struct SpeechUi {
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
    /// The file whose cache is looked up as soon as its audio track is known.
    check_for: Option<String>,
    /// The delete dialog is open, or the deletion runs.
    deleting: bool,
    /// The loaded file is on a disk (decided once per load, from its spelling).
    local: bool,
    /// Tells the translations that follow the generated text when it grows.
    pub feed: Arc<Feed>,
}

impl SpeechUi {
    pub(super) fn new(dirs: Dirs) -> SpeechUi {
        SpeechUi {
            dirs,
            events: Events::new(),
            run: None,
            next_session: 1,
            position: Arc::new(AtomicU64::new(0f64.to_bits())),
            track: None,
            language: None,
            check_for: None,
            deleting: false,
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
    strings::text_with(key, &[("percent", &percent.to_string())])
}

/// The track title: `Generated (Italian)`, or `Generated` when the language is not known.
pub(super) fn track_title(language: Option<&str>) -> String {
    match language.filter(|l| !l.is_empty()) {
        Some(code) => {
            let name =
                strings::language_name(code).map_or_else(|| code.to_uppercase(), str::to_string);
            strings::text_with(Key::SpeechTrackTitle, &[("language", &name)])
        }
        None => strings::text(Key::SpeechTrackTitleUnknown).to_string(),
    }
}

/// The external subtitle tracks of the player that were loaded from `path`: their ids and whether each
/// is the selected one, read from the track list.
pub(super) fn external_tracks(player: &Player, path: &str) -> Vec<(i64, bool)> {
    let Some(count) = player
        .mpv_property("track-list/count")
        .ok()
        .and_then(|c| c.trim().parse::<usize>().ok())
    else {
        return Vec::new();
    };
    (0..count)
        .filter_map(|i| {
            let property = |name: &str| player.mpv_property(&format!("track-list/{i}/{name}")).ok();
            if property("type")? != "sub" || property("external-filename")? != path {
                return None;
            }
            Some((
                property("id")?.trim().parse().ok()?,
                property("selected").is_some_and(|s| s.trim() == "yes"),
            ))
        })
        .collect()
}

/// The id mpv gave the external subtitle `path`, read from its track list.
pub(super) fn find_track_id(player: &Player, path: &str) -> Option<i64> {
    external_tracks(player, path).first().map(|t| t.0)
}

/// Puts `add` into the player as a subtitle track titled `title` and takes out the earlier tracks made
/// from the files in `remove`; it works for any SRT (generated or translated). What is selected stays as
/// it was: the new track is selected when one of the removed ones was, or when `select_new`; otherwise
/// the selection (a track of the file, or none) is put back, because mpv's own `auto` would pick the new
/// track when nothing is selected. Returns the id of the new track. Blocks on the player: call it from a
/// thread of its own.
pub(super) fn swap_track(
    player: &Player,
    remove: &[String],
    add: &str,
    title: &str,
    select_new: bool,
) -> CoreResult<Option<i64>> {
    let before = player
        .mpv_property("sid")
        .ok()
        .map(|s| s.trim().to_string());
    let mut was_selected = false;
    for path in remove {
        for (id, selected) in external_tracks(player, path) {
            was_selected |= selected;
            let _ = player.mpv_command(&["sub-remove", &id.to_string()]);
        }
    }
    player.mpv_command(&["sub-add", add, "auto", title])?;
    let id = find_track_id(player, add);
    log::debug!(
        "subtitle track swap: sid before {before:?}, was selected {was_selected}, select new {select_new}, new id {id:?}"
    );
    match (id, was_selected || select_new) {
        (Some(id), true) => {
            let _ = player.mpv_command(&["set", "sid", &id.to_string()]);
        }
        (_, false) => {
            // Back to what was there: the track of the file that was selected, or none.
            // Set without looking first: mpv may pick the new track a moment after `sub-add` returns, so what
            // `sid` says right now proves nothing.
            let restore = before
                .filter(|s| s != "auto")
                .unwrap_or_else(|| "no".to_string());
            let _ = player.mpv_command(&["set", "sid", &restore]);
        }
        (None, true) => {}
    }
    Ok(id)
}

impl Inner {
    /// Connects the events of the feature to the window (main thread, once).
    pub(super) fn install_speech(self: &Rc<Self>) {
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

    /// The id mpv gave the generated track, once it is added.
    pub(super) fn speech_track_id(&self) -> Option<i64> {
        self.speech.borrow().track.as_ref().and_then(|t| t.id)
    }

    /// The language whisper detected for the generated track.
    pub(super) fn speech_language(&self) -> Option<String> {
        self.speech.borrow().language.clone()
    }

    /// The cache entry of the generated track: its file name without the extension.
    pub(super) fn speech_track_key(&self) -> Option<String> {
        self.speech
            .borrow()
            .track
            .as_ref()
            .and_then(|t| t.srt.file_stem())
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
        let (wanted, loading) = {
            let s = self.s.borrow();
            (s.wanted, s.loading > 0)
        };
        wanted
            && !loading
            && !self.is_audio()
            && !self.cast_active()
            && info.duration > 0.0
            && logic::audio_stream_index(
                &self.controller.tracks(),
                self.controller.state().audio_track,
            )
            .is_some()
            && self.speech.borrow().local
    }

    pub(super) fn speech_menu_state(&self) -> (SpeechMenu, bool) {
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

    /// The labels of the menu follow the run (not while a menu is open: its model is swapped when it opens).
    fn speech_menu_changed(self: &Rc<Self>) {
        if !self.s.borrow().popover_open {
            self.refresh_menu();
        }
    }

    /// The menu entry: start, or stop what runs.
    pub(super) fn speech_toggle(self: &Rc<Self>) {
        if self.speech.borrow().run.is_some() {
            self.speech_cancel(true);
        } else {
            self.speech_start();
        }
    }

    pub(super) fn speech_set_language(self: &Rc<Self>, language: Option<String>) {
        let mut settings = self.controller.settings();
        if settings.speech_language != language {
            settings.speech_language = language;
            self.controller.update_settings(settings);
        }
    }

    fn speech_start(self: &Rc<Self>) {
        if !self.can_generate_subtitles() {
            return;
        }
        if self.speech_deleting_notice() {
            return;
        }
        let Some(info) = self.controller.media() else {
            return;
        };
        let st = self.controller.state();
        // The stream that plays, never another one: an external audio file cannot be recognized.
        let Some(audio_index) =
            logic::audio_stream_index(&self.controller.tracks(), st.audio_track)
        else {
            return;
        };
        let Some(ffmpeg) = crate::cast::find_ffmpeg() else {
            self.osd(
                || strings::text(Key::SpeechErrorFfmpeg).to_string(),
                theme::OSD_HOLD_ERROR,
            );
            return;
        };
        let settings = self.controller.settings();
        let handle = Handle::new();
        let (session, config) = {
            let mut speech = self.speech.borrow_mut();
            let session = speech.next_session;
            speech.next_session += 1;
            speech
                .position
                .store(st.position.to_bits(), Ordering::SeqCst);
            let feed_run = speech.feed.started();
            let config = worker::Config {
                session,
                events: Arc::clone(&speech.events),
                media: PathBuf::from(&info.path),
                duration: info.duration,
                audio_index,
                ffmpeg,
                dirs: speech.dirs.clone(),
                choice: settings.speech_model,
                turbo_rtf: settings.speech_turbo_rtf,
                language: settings.speech_language.clone(),
                position: Arc::clone(&speech.position),
                stop: Arc::clone(&handle.stop),
                slot: Arc::clone(&handle.slot),
                feed: Arc::clone(&speech.feed),
                feed_run,
            };
            (session, config)
        };
        let feed_run = config.feed_run;
        if let Err(e) = worker::spawn(config) {
            log::warn!("speech: cannot start the thread: {e}");
            self.speech.borrow().feed.ended(feed_run);
            self.osd(
                || strings::text(Key::SpeechErrorUnknown).to_string(),
                theme::OSD_HOLD_ERROR,
            );
            return;
        }
        self.speech.borrow_mut().run = Some(Run {
            session,
            audio_index,
            phase: Phase::Preparing,
            percent: 0,
            handle,
        });
        self.osd(
            || strings::text(Key::OsdSpeechStarting).to_string(),
            theme::OSD_HOLD,
        );
        self.speech_menu_changed();
    }

    /// Ends the run. `notice` shows that it was stopped.
    pub(super) fn speech_cancel(self: &Rc<Self>, notice: bool) {
        let Some(run) = self.speech.borrow_mut().run.take() else {
            return;
        };
        run.handle.cancel();
        if notice {
            let key = if matches!(run.phase, Phase::Downloading(_)) {
                Key::OsdSpeechDownloadCancelled
            } else {
                Key::OsdSpeechStopped
            };
            self.osd(move || strings::text(key).to_string(), theme::OSD_HOLD);
        }
        self.speech_menu_changed();
    }

    /// A file was loaded: a run belongs to the file it started on; and generated subtitles from
    /// an earlier run are looked up once the audio track is known.
    pub(super) fn speech_loaded(self: &Rc<Self>, info: &MediaInfo) {
        speech::file_changed();
        // A run belongs to the load it started on, a reload of the same path included.
        self.speech_cancel(false);
        {
            let mut speech = self.speech.borrow_mut();
            // A file that was just loaded has none of the tracks that were added to the one before (or to an
            // earlier load of this one): the track is added again when the next chunk arrives or the cache is found.
            if speech.track.as_ref().is_some_and(|t| t.path != info.path) {
                speech.language = None;
            }
            speech.track = None;
            speech.local = logic::is_local_file(&info.path);
            // Whether the folder of the cache exists is looked at by the thread that looks for the cache, not here.
            let lookup = speech.run.is_none()
                && self.controller.persists()
                && info.kind == lanterna_core::MediaKind::Video
                && logic::has_audio(&info.tracks)
                && speech.local;
            speech.check_for = lookup.then(|| info.path.clone());
        }
        // No lookup yet: the playback state seen now may still be the one of the file before. The
        // state that follows the load carries its own path and audio track.
    }

    /// The lookup made for `audio_index` and `spoken` still matches the playback.
    fn cache_lookup_is_current(
        &self,
        path: &str,
        audio_index: u32,
        spoken: &Option<String>,
    ) -> bool {
        let st = self.controller.state();
        st.path.as_deref() == Some(path)
            && logic::audio_stream_index(&self.controller.tracks(), st.audio_track)
                == Some(audio_index)
            && self.controller.settings().speech_language == *spoken
    }

    /// A file is about to be opened: whatever was started for the one before is stale.
    /// A reload of the same path counts too, and so does an open that fails: the runs end and the
    /// track states start over, so no swap whose answer is now discarded leaves one stuck.
    pub(super) fn speech_opening(self: &Rc<Self>) {
        speech::file_changed();
        self.speech_cancel(false);
        self.translate_cancel_keeping_follow();
        if let Some(track) = self.speech.borrow_mut().track.as_mut() {
            track.reset_swap();
        }
        self.translate_forget_swap();
    }

    /// The playback state changed: the recognizer follows the position; a run ends when another
    /// audio track is chosen; a pending cache lookup starts once the audio track is known.
    pub(super) fn speech_state(self: &Rc<Self>) {
        // Called for every change of the playback state: nothing to do for most of them.
        {
            let speech = self.speech.borrow();
            if speech.run.is_none() && speech.check_for.is_none() {
                return;
            }
        }
        let st = self.controller.state();
        let run_audio = self.speech.borrow().run.as_ref().map(|r| r.audio_index);
        if let Some(run_audio) = run_audio {
            self.speech
                .borrow()
                .position
                .store(st.position.to_bits(), Ordering::SeqCst);
            if logic::run_audio_changed(&self.controller.tracks(), st.audio_track, run_audio) {
                self.speech_cancel(true);
            }
        }
        // The state of this load: it names the file, and its audio track is the one chosen for it.
        let current = st.path.is_some()
            && self
                .controller
                .media()
                .is_some_and(|i| st.path.as_deref() == Some(i.path.as_str()));
        if self.speech.borrow().check_for.is_some() && st.audio_track.is_some() && current {
            let Some(path) = self.speech.borrow_mut().check_for.take() else {
                return;
            };
            let Some(info) = self.controller.media() else {
                return;
            };
            if path != info.path {
                return;
            }
            let Some(index) = logic::audio_stream_index(&self.controller.tracks(), st.audio_track)
            else {
                return;
            };
            let (events, dirs) = {
                let speech = self.speech.borrow();
                (Arc::clone(&speech.events), speech.dirs.clone())
            };
            let language = self.controller.settings().speech_language;
            let spawned = std::thread::Builder::new()
                .name("lanterna-speech-cache".into())
                .spawn(move || {
                    worker::check_cache(
                        &events,
                        &dirs,
                        Path::new(&path),
                        &path,
                        index,
                        language.as_deref(),
                    );
                });
            if let Err(e) = spawned {
                log::warn!("speech: cannot look for generated subtitles: {e}");
            }
        }
    }

    /// Adds the generated subtitles to the file as a track, or replaces the track after it grew. mpv's own
    /// `sub-reload` drops the selection and the title of the track, so the track is removed and added again
    /// (see [`swap_track`]); it stays selected only if it was, and subtitles that were turned off stay off.
    /// The job does nothing when another file has been loaded by the time it runs.
    fn speech_show_track(self: &Rc<Self>, srt: PathBuf, language: Option<String>, select: bool) {
        if language.is_some() {
            self.speech.borrow_mut().language = language.clone();
        }
        let Some(info) = self.controller.media() else {
            return;
        };
        if self.controller.player().is_none() {
            return;
        }
        let path = info.path;
        let mut remove: Vec<String> = Vec::new();
        let (title, events) = {
            let mut speech = self.speech.borrow_mut();
            // Only the first time the track goes into the player is it selected for the viewer; when it grows later,
            // the choice made meanwhile (another track, or none) stays.
            let select = select
                && !speech
                    .track
                    .as_ref()
                    .is_some_and(|t| t.path == path && t.loaded.is_some());
            if let Some(track) = speech.track.as_mut().filter(|t| t.path == path) {
                track.srt = srt.clone();
                if track.adding {
                    track.reload = true;
                    return;
                }
                remove.extend(
                    track
                        .loaded
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned()),
                );
                track.adding = true;
                track.in_flight = Some(srt.clone());
            } else {
                speech.track = Some(GenTrack {
                    path: path.clone(),
                    srt: srt.clone(),
                    loaded: None,
                    in_flight: Some(srt.clone()),
                    id: None,
                    adding: true,
                    reload: false,
                });
            }
            let title = track_title(language.as_deref().or(speech.language.as_deref()));
            (title, (Arc::clone(&speech.events), select))
        };
        let (events, select) = events;
        let file_session = speech::file_session();
        // On the player's command queue, after any file load queued before it, so a swap never
        // interleaves with an open or another track command.
        self.controller
            .on_player("generated subtitles", move |player| {
                if speech::file_session() != file_session {
                    return;
                }
                let file = srt.to_string_lossy().into_owned();
                remove.push(file.clone());
                let added = swap_track(player, &remove, &file, &title, select);
                let id = added.as_ref().ok().copied().flatten();
                if let Err(e) = &added {
                    log::warn!("speech: cannot add the generated subtitles: {e}");
                }
                events.push(SpeechEvent::TrackAdded {
                    path,
                    file: file_session,
                    id,
                });
            });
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
                        || strings::text(Key::OsdSpeechStarting).to_string(),
                        theme::OSD_HOLD,
                    );
                }
                self.speech_menu_changed();
            }
            SpeechEvent::Progress { session, percent } if self.speech_run_is(session) => {
                let phase = self.speech.borrow_mut().run.as_mut().map(|run| {
                    run.percent = percent;
                    run.phase
                });
                if let Some(Phase::Downloading(part)) = phase {
                    self.osd(move || download_text(part, percent), theme::OSD_HOLD);
                }
                self.speech_menu_changed();
            }
            SpeechEvent::Track {
                session,
                srt,
                language,
            } if self.speech_run_is(session) => {
                self.speech_show_track(srt, language, true);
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
                        || strings::text(Key::OsdSpeechDone).to_string(),
                        theme::OSD_HOLD,
                    ),
                    Outcome::Failed(fail) => self.osd(
                        move || strings::text(failure_key(fail)).to_string(),
                        theme::OSD_HOLD_ERROR,
                    ),
                    Outcome::Cancelled | Outcome::Declined => {}
                }
                self.speech_menu_changed();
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
            SpeechEvent::Cached {
                path,
                srt,
                language,
                audio_index,
                spoken,
            } => {
                let current = self.controller.media().is_some_and(|i| i.path == path);
                if current && !self.cache_lookup_is_current(&path, audio_index, &spoken) {
                    // The audio track or the spoken language changed while the lookup ran: look again.
                    self.speech.borrow_mut().check_for = Some(path);
                    self.speech_state();
                } else if current && self.speech.borrow().run.is_none() {
                    let select = self.controller.state().subtitle_track.is_none()
                        && self.controller.settings().subtitle_mode != SubtitleMode::Off;
                    self.speech_show_track(srt, language, select);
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
                            std::mem::take(&mut track.reload) && id.is_some()
                        }
                        None => false,
                    }
                };
                // The file grew while the track was being replaced.
                let again = again.then(|| {
                    let speech = self.speech.borrow();
                    speech
                        .track
                        .as_ref()
                        .map(|t| (t.srt.clone(), speech.language.clone()))
                });
                if let Some(Some((srt, language))) = again {
                    self.speech_show_track(srt, language, false);
                }
                self.refresh_menu_if_closed();
            }
            SpeechEvent::ModelsDeleted(result) => {
                self.speech.borrow_mut().deleting = false;
                match result {
                    Some(true) => self.osd(
                        || strings::text(Key::OsdSpeechDeleted).to_string(),
                        theme::OSD_HOLD,
                    ),
                    Some(false) => self.osd(
                        || strings::text(Key::OsdSpeechDeleteFailed).to_string(),
                        theme::OSD_HOLD_ERROR,
                    ),
                    None => {}
                }
                self.refresh_settings_rows();
            }
            // Events of a run that is over.
            _ => {}
        }
    }

    pub(super) fn refresh_menu_if_closed(self: &Rc<Self>) {
        if !self.s.borrow().popover_open {
            self.refresh_menu();
        }
    }

    /// Bytes the speech models use on the disk.
    pub(super) fn speech_space(&self) -> u64 {
        catalog::space_used(&self.speech.borrow().dirs.models)
    }

    /// While the models are being deleted no run may start (it would resolve or download files the
    /// deletion removes): says so and returns true.
    pub(super) fn speech_deleting_notice(self: &Rc<Self>) -> bool {
        if !self.speech.borrow().deleting {
            return false;
        }
        self.osd(
            || strings::text(Key::SpeechDeleteBusy).to_string(),
            theme::OSD_HOLD,
        );
        true
    }

    /// The Delete button of the settings: asks, then removes the models. Refused while a run uses them.
    pub(super) fn speech_delete_models(self: &Rc<Self>) {
        let phase = self.speech.borrow().run.as_ref().map(|r| r.phase);
        if logic::models_busy(phase, self.translate.borrow().phase()) {
            self.osd(
                || strings::text(Key::SpeechDeleteBusy).to_string(),
                theme::OSD_HOLD,
            );
            return;
        }
        // A run that only waits (for the playback, for the text) goes away with its server.
        self.speech_cancel(false);
        self.translate_cancel(false);
        if std::mem::replace(&mut self.speech.borrow_mut().deleting, true) {
            return;
        }
        let text = strings::text_with(
            Key::SpeechDeleteConfirm,
            &[("size", &logic::megabytes(self.speech_space()).to_string())],
        );
        let (events, root) = {
            let speech = self.speech.borrow();
            (Arc::clone(&speech.events), speech.dirs.models.clone())
        };
        confirm::ask(&self.window, &text, Buttons::YesNo, move |yes| {
            if !yes {
                events.push(SpeechEvent::ModelsDeleted(None));
                return;
            }
            let events = Arc::clone(&events);
            let spawned = std::thread::Builder::new()
                .name("lanterna-speech-delete".into())
                .spawn({
                    let (events, root) = (Arc::clone(&events), root);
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
        });
    }

    /// The window is closing: nothing may keep running.
    pub(super) fn speech_shutdown(self: &Rc<Self>) {
        self.speech_cancel(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::Lang;

    #[test]
    fn the_track_title_names_the_detected_language() {
        strings::set_language(Lang::En);
        assert_eq!(track_title(Some("it")), "Generated (Italian)");
        assert_eq!(track_title(Some("sv")), "Generated (Swedish)");
        assert_eq!(track_title(Some("xx")), "Generated (XX)");
        assert_eq!(track_title(None), "Generated");
        assert_eq!(track_title(Some("")), "Generated");
        strings::set_language(Lang::It);
        assert_eq!(track_title(Some("en")), "Generati (Inglese)");
    }

    #[test]
    fn every_failure_has_its_own_message() {
        let all = [
            Fail::Network,
            Fail::Corrupt,
            Fail::Disk,
            Fail::Extract,
            Fail::Unavailable,
            Fail::Engine,
            Fail::MissingFfmpeg,
            Fail::Unknown,
        ];
        let keys: Vec<_> = all.iter().map(|f| failure_key(*f) as usize).collect();
        let mut unique = keys.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), keys.len());
    }

    #[test]
    fn the_progress_message_names_the_part_being_downloaded() {
        strings::set_language(Lang::En);
        assert_eq!(
            download_text(Part::Engine, 42),
            "Downloading speech engine… 42%"
        );
        assert_eq!(
            download_text(Part::Model, 7),
            "Downloading speech model… 7%"
        );
    }
}
