//! Generated subtitles on the application side: the menu entry, the run (its thread lives in
//! `speech/`), the track in mpv and the settings rows. Everything here is quick; the recognizer
//! and the downloads run on their own threads and only send events.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use lanterna_core::speech::catalog;
use lanterna_core::{MediaInfo, SubtitleMode, TrackKind};

use crate::app::App;
use crate::controls::osd::Osd;
use crate::dialogs::{self, Buttons};
use crate::menus::menu::{SpeechMenu, SpeechRun};
use crate::speech::logic;
use crate::speech::platform::{GenerationConfig, Handle, WindowsPlatform};
use crate::speech::{Dirs, Fail, Outcome, Phase, SpeechEvent};
use crate::strings::{self, Key};
use crate::video::engine::CoreEvent;
use lanterna_core::speech::coord::Feed;
use lanterna_core::speech::worker;
use windows::Win32::Foundation::HWND;

/// A run in progress.
struct Run {
    session: u64,
    /// The file it works on.
    path: String,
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
    /// The SRT that the `sub-add` on its way is adding.
    in_flight: Option<PathBuf>,
    /// The id mpv gave it, once added.
    id: Option<i64>,
    /// `sub-add` is on its way.
    adding: bool,
    /// The file grew while it was being added: reload once the id is known.
    reload: bool,
}

pub(crate) struct SpeechUi {
    pub dirs: Dirs,
    run: Option<Run>,
    next_session: u64,
    /// The playback position (`f64` bits) that the recognizer reads.
    position: Arc<AtomicU64>,
    track: Option<GenTrack>,
    /// The language of the generated track, for its title.
    language: Option<String>,
    /// The audio stream the generated track was made from.
    stream: Option<u32>,
    /// The audio stream playing, as last seen: a change to another one is the viewer switching audio.
    audio: Option<u32>,
    /// The file whose cache is looked up as soon as its audio track is known.
    check_for: Option<String>,
    /// The delete dialog is open.
    deleting: bool,
    /// The loaded file is on a disk or share (decided once per load, from its spelling).
    local: bool,
    /// Tells the translations that follow the generated text when it grows.
    pub feed: Arc<Feed>,
}

impl SpeechUi {
    /// The generated track now shows the cache entry whose language is `language`: the language and
    /// the title of the track. Each audio track (and each forced language) has its own entry, so an
    /// entry not detected yet has no language: the one of the entry shown before is not carried over.
    fn shown_entry(&mut self, language: Option<String>, stream: Option<u32>) -> String {
        self.language = language;
        self.stream = stream;
        track_title(self.language.as_deref())
    }

    pub(crate) fn new(dirs: Dirs) -> SpeechUi {
        SpeechUi {
            dirs,
            run: None,
            next_session: 1,
            position: Arc::new(AtomicU64::new(0f64.to_bits())),
            track: None,
            language: None,
            stream: None,
            audio: None,
            check_for: None,
            deleting: false,
            local: false,
            feed: Arc::new(Feed::default()),
        }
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

impl App {
    pub(super) fn speech_adding_track(&self) -> bool {
        self.speech.track.as_ref().is_some_and(|t| t.adding)
    }

    pub(super) fn speech_may_be_asking(&self) -> bool {
        self.speech.deleting
            || self
                .speech
                .run
                .as_ref()
                .is_some_and(|r| r.phase == Phase::Preparing)
    }

    /// The id mpv gave the generated track, once it is added.
    pub(super) fn speech_track_id(&self) -> Option<i64> {
        self.speech.track.as_ref().and_then(|t| t.id)
    }

    /// The language whisper detected for the generated track.
    pub(super) fn speech_language(&self) -> Option<String> {
        self.speech.language.clone()
    }

    /// The cache entry of the generated track: its file name without the extension.
    pub(super) fn speech_track_key(&self) -> Option<String> {
        self.speech
            .track
            .as_ref()
            .and_then(|t| t.srt.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
    }

    fn speech_run_is(&self, session: u64) -> bool {
        self.speech
            .run
            .as_ref()
            .is_some_and(|r| r.session == session)
    }

    /// Subtitles can be generated for the loaded file: a local video with an audio stream of its
    /// own, and the TV is not playing it.
    fn can_generate_subtitles(&self) -> bool {
        let Some(info) = self.info.as_ref() else {
            return false;
        };
        self.has_media
            && !self.loading
            && self.profile.speech
            && !self.cast_active()
            && info.duration > 0.0
            && logic::audio_stream_index(&info.tracks, self.st.audio_track).is_some()
            && self.speech.local
    }

    pub(crate) fn speech_menu_state(&self) -> (SpeechMenu, bool) {
        let run = match self.speech.run.as_ref() {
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
                language: self.settings.speech_language.clone(),
            },
            self.can_generate_subtitles(),
        )
    }

    /// The menu entry: start, or stop what runs.
    pub(crate) fn speech_toggle(&mut self) {
        if self.speech.run.is_some() {
            self.speech_cancel(true);
        } else {
            self.speech_start();
        }
    }

    pub(crate) fn speech_set_language(&mut self, language: Option<String>) {
        if self.settings.speech_language != language {
            self.settings.speech_language = language;
            self.commit_settings(false);
        }
    }

    fn speech_start(&mut self) {
        if !self.can_generate_subtitles() || self.shutting_down {
            return;
        }
        let Some(info) = self.info.as_ref() else {
            return;
        };
        // `can_generate_subtitles` already requires an internal audio track to be selected.
        let Some(audio_index) = logic::audio_stream_index(&info.tracks, self.st.audio_track) else {
            return;
        };
        let Some(ffmpeg) = super::procs::bundled_ffmpeg() else {
            return;
        };
        let session = self.speech.next_session;
        self.speech.next_session += 1;
        let handle = Handle::new();
        self.speech
            .position
            .store(self.st.position.to_bits(), Ordering::SeqCst);
        let feed_run = self.speech.feed.started();
        let config = GenerationConfig {
            session,
            media: PathBuf::from(&info.path),
            duration: info.duration,
            audio_index,
            ffmpeg,
            dirs: self.speech.dirs.clone(),
            choice: self.settings.speech_model,
            turbo_rtf: self.settings.speech_turbo_rtf,
            language: self.settings.speech_language.clone(),
            position: Arc::clone(&self.speech.position),
            handle: handle.clone(),
            save_next_to_video: self.settings.save_subtitles_next_to_video,
            feed: Arc::clone(&self.speech.feed),
            feed_run,
        };
        let path = info.path.clone();
        let platform = WindowsPlatform::new(Arc::clone(&self.events), self.hwnd);
        if let Err(e) = worker::spawn(platform, config) {
            log::warn!("speech: cannot start the thread: {e}");
            self.osd(Osd::error(Key::SpeechErrorUnknown));
            return;
        }
        self.speech.run = Some(Run {
            session,
            path,
            audio_index,
            phase: Phase::Preparing,
            percent: 0,
            handle,
        });
        self.osd(Key::OsdSpeechStarting);
    }

    /// Ends the run. `notice` shows that it was stopped.
    pub(crate) fn speech_cancel(&mut self, notice: bool) {
        let Some(run) = self.speech.run.take() else {
            return;
        };
        run.handle.cancel();
        if notice {
            let key = if matches!(run.phase, Phase::Downloading(_)) {
                Key::OsdSpeechDownloadCancelled
            } else {
                Key::OsdSpeechStopped
            };
            self.osd(key);
        }
    }

    /// A file was loaded: a run belongs to the file it started on; and generated subtitles from
    /// an earlier run are looked up once the audio track is known.
    pub(crate) fn speech_loaded(&mut self, info: &MediaInfo) {
        if self
            .speech
            .run
            .as_ref()
            .is_some_and(|r| r.path != info.path)
        {
            self.speech_cancel(false);
        }
        // A file that was just loaded has none of the tracks that were added to the one before (or to an
        // earlier load of this one): the track is added again when the next chunk arrives or the cache is found.
        if self
            .speech
            .track
            .as_ref()
            .is_some_and(|t| t.path != info.path)
        {
            self.speech.language = None;
            self.speech.stream = None;
        }
        // The first audio track of a load is not a switch.
        self.speech.audio = None;
        self.speech.track = None;
        self.speech.local = logic::is_local_file(&info.path);
        // Whether the folder of the cache exists is looked at by the thread that looks for the cache, not here.
        let lookup = self.speech.run.is_none()
            && !self.opts.measure
            && lanterna_core::MediaProfile::for_info(info).speech
            && logic::cache_lookup_possible(&info.tracks, self.speech.local);
        self.speech.check_for = lookup.then(|| info.path.clone());
    }

    /// The playback state changed: the recognizer follows the position; the generated subtitles follow
    /// another audio track when it is chosen (see [`Self::speech_audio_switched`]); a pending cache lookup
    /// starts once the audio track is known.
    pub(crate) fn speech_state(&mut self) {
        if self.speech.run.is_some() {
            self.speech
                .position
                .store(self.st.position.to_bits(), Ordering::SeqCst);
        }
        let audio = self
            .info
            .as_ref()
            .and_then(|i| logic::audio_stream_index(&i.tracks, self.st.audio_track));
        if audio.is_some() {
            let left = std::mem::replace(&mut self.speech.audio, audio);
            if let Some(left) = left.filter(|l| Some(*l) != audio) {
                self.speech_audio_switched(left);
            }
        }
        if self.speech.check_for.is_some() && self.st.audio_track.is_some() {
            let (Some(path), Some(info)) = (self.speech.check_for.take(), self.info.as_ref())
            else {
                return;
            };
            if path != info.path {
                return;
            }
            let Some(index) = logic::audio_stream_index(&info.tracks, self.st.audio_track) else {
                return;
            };
            let (events, subtitles) =
                (Arc::clone(&self.events), self.speech.dirs.subtitles.clone());
            let lookup = worker::Lookup {
                path,
                file: crate::speech::file_session(),
                audio_index: index,
                spoken: self.settings.speech_language.clone(),
            };
            let spawned = std::thread::Builder::new()
                .name("lanterna-speech-cache".into())
                .spawn(move || {
                    events.push(CoreEvent::Speech(worker::look_up(&subtitles, lookup)));
                });
            if let Err(e) = spawned {
                log::warn!("speech: cannot look for generated subtitles: {e}");
            }
        }
    }

    /// The viewer switched from the audio stream `left` to the one playing now. Generated subtitles that say
    /// what the audio said move to the new audio: the run starts again on it, which shows what is saved for
    /// that audio at once and goes on from there. Any other subtitles stay, and so does the run that makes
    /// them: nothing is stopped.
    fn speech_audio_switched(&mut self, left: u32) {
        let Some(info) = self.info.as_ref() else {
            return;
        };
        let left_language = info
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio && !t.external)
            .nth(left as usize)
            .and_then(|t| t.lang.clone());
        let shown_is_generated =
            self.speech_track_id().is_some() && self.speech_track_id() == self.st.subtitle_track;
        // A run that already moved to another stream (a quick second switch) feeds the generated
        // track shown: the subtitles are those of its stream, whatever is on screen until its
        // first text arrives.
        let (stream, language) = logic::generated_source(
            self.speech.run.as_ref().map(|r| r.audio_index),
            self.speech.stream,
            self.speech.language.as_deref(),
        );
        if !logic::follows_audio(
            shown_is_generated,
            stream,
            language.as_deref(),
            left,
            left_language.as_deref(),
        ) {
            return;
        }
        let Some(now) = logic::audio_stream_index(&info.tracks, self.st.audio_track) else {
            return;
        };
        if self
            .speech
            .run
            .as_ref()
            .is_some_and(|r| r.audio_index == now)
            || !self.can_generate_subtitles()
        {
            return;
        }
        log::info!("speech: the generated subtitles follow the audio from stream {left} to {now}");
        self.speech_cancel(false);
        self.speech_start();
    }

    /// Adds the generated subtitles to the file as a track, or replaces the track after it grew. mpv's own
    /// `sub-reload` drops the selection and the title of the track, so the track is removed and added again
    /// (see `Player::replace_external_subtitle`); it stays selected only if it was, and subtitles that were turned off stay off.
    /// The job does nothing when another file has been loaded by the time the player gets to it.
    fn speech_show_track(
        &mut self,
        srt: PathBuf,
        language: Option<String>,
        stream: Option<u32>,
        select: bool,
    ) {
        let title = self.speech.shown_entry(language, stream);
        let Some(path) = self.info.as_ref().map(|i| i.path.clone()) else {
            return;
        };
        let mut remove: Vec<String> = Vec::new();
        // Only the first time the track goes into the player is it selected for the viewer; when it grows later,
        // the choice made meanwhile (another track, or none) stays.
        let select = select
            && !self
                .speech
                .track
                .as_ref()
                .is_some_and(|t| t.path == path && t.loaded.is_some());
        if let Some(track) = self.speech.track.as_mut().filter(|t| t.path == path) {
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
            self.speech.track = Some(GenTrack {
                path: path.clone(),
                srt: srt.clone(),
                loaded: None,
                in_flight: Some(srt.clone()),
                id: None,
                adding: true,
                reload: false,
            });
        }
        let (events, file_session) = (Arc::clone(&self.events), crate::speech::file_session());
        self.engine.run("add generated subtitles", move |p| {
            if crate::speech::file_session() != file_session {
                return Ok(());
            }
            let file = srt.to_string_lossy().into_owned();
            remove.push(file.clone());
            let added = p.replace_external_subtitle(&remove, &file, &title, select);
            let id = added.as_ref().ok().copied().flatten();
            events.push(CoreEvent::Speech(SpeechEvent::TrackAdded {
                path,
                file: file_session,
                id,
            }));
            added.map(|_| ())
        });
    }

    pub(crate) fn on_speech_event(&mut self, event: SpeechEvent) {
        match event {
            SpeechEvent::Phase { session, phase } if self.speech_run_is(session) => {
                let was_generating = self
                    .speech
                    .run
                    .as_ref()
                    .is_some_and(|r| matches!(r.phase, Phase::Generating | Phase::Waiting));
                if let Some(run) = self.speech.run.as_mut() {
                    run.phase = phase;
                    if matches!(phase, Phase::Preparing | Phase::Downloading(_))
                        || (phase == Phase::Generating && !was_generating && run.percent == 100)
                    {
                        run.percent = 0;
                    }
                }
                if phase == Phase::Generating && !was_generating {
                    self.osd(Key::OsdSpeechStarting);
                }
            }
            SpeechEvent::Progress { session, percent } if self.speech_run_is(session) => {
                let phase = self.speech.run.as_mut().map(|run| {
                    run.percent = percent;
                    run.phase
                });
                if let Some(Phase::Downloading(part)) = phase {
                    self.osd(Osd::SpeechDownload(part, percent));
                }
            }
            SpeechEvent::Track {
                session,
                srt,
                language,
            } if self.speech_run_is(session) => {
                let stream = self.speech.run.as_ref().map(|r| r.audio_index);
                self.speech_show_track(srt, language, stream, true);
                // A translation that had caught up with this text goes on.
                self.translate_generation_grew();
                self.auto_check();
            }
            SpeechEvent::Measured { session, rtf } if self.speech_run_is(session) => {
                log::info!("speech: the turbo model runs at {rtf:.1}x real time");
                self.settings.speech_turbo_rtf = Some((rtf * 10.0).round() / 10.0);
                self.commit_settings(false);
            }
            SpeechEvent::Finished { session, outcome } if self.speech_run_is(session) => {
                self.speech.run = None;
                match outcome {
                    Outcome::Complete => self.osd(Key::OsdSpeechDone),
                    Outcome::Failed(fail) => self.osd(Osd::error(failure_key(fail))),
                    Outcome::Cancelled | Outcome::Declined => {}
                }
            }
            // A late answer for a file that is not the loaded one any more.
            SpeechEvent::Cached { file, .. } if file != crate::speech::file_session() => {}
            SpeechEvent::Cached {
                path,
                srt,
                language,
                audio_index,
                ..
            } => {
                let current = self.info.as_ref().is_some_and(|i| i.path == path);
                if let Some(srt) = srt.filter(|_| current && self.speech.run.is_none()) {
                    let select = self.st.subtitle_track.is_none()
                        && self.settings.subtitle_mode != SubtitleMode::Off;
                    self.speech_show_track(srt, language, Some(audio_index), select);
                    self.auto_check();
                }
            }
            // A late answer for a file that is not the loaded one any more.
            SpeechEvent::TrackAdded { file, .. } if file != crate::speech::file_session() => {}
            SpeechEvent::TrackAdded { path, id, .. } => {
                let again = match self.speech.track.as_mut().filter(|t| t.path == path) {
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
                };
                // The file grew while the track was being replaced.
                if let (true, Some(track)) = (again, self.speech.track.as_ref()) {
                    let srt = track.srt.clone();
                    let (language, stream) = (self.speech.language.clone(), self.speech.stream);
                    self.speech_show_track(srt, language, stream, false);
                }
                self.auto_check();
            }
            SpeechEvent::ModelsDeleted(result) => {
                self.auto_refresh_engine();
                self.speech.deleting = false;
                if result.is_some() {
                    // The user said yes: the dialog thread stopped the runs, now their state goes too.
                    self.speech_cancel(false);
                    self.translate_cancel(false);
                }
                match result {
                    Some(true) => self.osd(Key::OsdSpeechDeleted),
                    Some(false) => self.osd(Osd::error(Key::OsdSpeechDeleteFailed)),
                    None => {}
                }
                self.commit_settings(true);
            }
            SpeechEvent::Translate(event) => self.on_translate_event(event),
            // Events of a run that is over.
            _ => {}
        }
    }

    /// Bytes the speech models use on the disk.
    pub(crate) fn speech_space(&self) -> u64 {
        catalog::space_used(&self.speech.dirs.models)
    }

    /// The Delete button of the settings: asks, then removes the models. Refused while a run uses them.
    pub(crate) fn speech_delete_models(&mut self) {
        if logic::models_busy(
            self.speech.run.as_ref().map(|r| r.phase),
            self.translate.phase(),
        ) {
            self.osd(Osd::warning(Key::SpeechDeleteBusy));
            return;
        }
        if self.speech.deleting {
            return;
        }
        self.speech.deleting = true;
        // A run that only waits (for the playback, for the text) goes away with its server, but only
        // once the user has said yes: the dialog thread stops it then and waits for the server to exit.
        let runs: Vec<Handle> = self
            .speech
            .run
            .iter()
            .map(|r| r.handle.clone())
            .chain(self.translate.run_handle())
            .collect();
        let text = strings::text_with(
            Key::SpeechDeleteConfirm,
            &[("size", &logic::megabytes(self.speech_space()).to_string())],
        );
        let (events, owner, root) = (
            Arc::clone(&self.events),
            self.hwnd.0 as isize,
            self.speech.dirs.models.clone(),
        );
        let spawned = std::thread::Builder::new()
            .name("lanterna-speech-delete".into())
            .spawn(move || {
                let result =
                    dialogs::ask(HWND(owner as *mut _), &text, Buttons::YesNo).then(|| {
                        for run in &runs {
                            run.stop.store(true, Ordering::SeqCst);
                            run.slot.stop_and_wait();
                        }
                        let removed = catalog::remove_all(&root);
                        if let Err(e) = &removed {
                            log::warn!("speech: cannot delete {}: {e}", root.display());
                        }
                        removed.is_ok()
                    });
                events.push(CoreEvent::Speech(SpeechEvent::ModelsDeleted(result)));
            });
        if let Err(e) = spawned {
            log::warn!("speech: cannot start the delete dialog: {e}");
            self.speech.deleting = false;
        }
    }

    /// The window is closing: nothing may keep running.
    pub(crate) fn speech_shutdown(&mut self) {
        self.speech_cancel(false);
    }
}

#[cfg(test)]
mod tests;
