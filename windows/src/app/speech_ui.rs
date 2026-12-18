//! Generated subtitles on the application side: the menu entry, the run (its thread lives in
//! `speech/`), the track in mpv and the settings rows. Everything here is quick; the recognizer
//! and the downloads run on their own threads and only send events.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use lanterna_core::speech::catalog;
use lanterna_core::{MediaInfo, Player, Result as CoreResult, SubtitleMode, TrackKind};

use super::{App, Osd};
use crate::dialogs::{self, Buttons};
use crate::engine::CoreEvent;
use crate::menu::{SpeechMenu, SpeechRun};
use crate::speech::coord::Feed;
use crate::speech::logic;
use crate::speech::worker::{self, Handle};
use crate::speech::{Dirs, Fail, Outcome, Phase, SpeechEvent};
use crate::strings::{self, Key};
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

pub(super) struct SpeechUi {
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

    pub(super) fn new(dirs: Dirs) -> SpeechUi {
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
            let name = strings::language_name(code).map_or_else(|| code.to_uppercase(), str::to_string);
            strings::text_with(Key::SpeechTrackTitle, &[("language", &name)])
        }
        None => strings::text(Key::SpeechTrackTitleUnknown).to_string(),
    }
}

/// The external subtitle tracks of the player that were loaded from `path`: their ids and whether each
/// is the selected one, read from the track list.
pub(super) fn external_tracks(player: &Player, path: &str) -> Vec<(i64, bool)> {
    let Some(count) = player.mpv_property("track-list/count").ok().and_then(|c| c.trim().parse::<usize>().ok()) else { return Vec::new() };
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

/// The id mpv gave the external subtitle `path`, read from its track list.
pub(super) fn find_track_id(player: &Player, path: &str) -> Option<i64> {
    external_tracks(player, path).first().map(|t| t.0)
}

/// Puts `add` into the player as a subtitle track and takes out the earlier tracks made from the files in
/// `remove`. What is selected stays as it was: the new track is selected when one of the removed ones was,
/// or when `select_new`; otherwise the selection (a track of the file, or none) is put back, because mpv's
/// own `auto` would pick the new track when nothing is selected. Returns the id of the new track.
pub(super) fn swap_track(player: &Player, remove: &[String], add: &str, title: &str, select_new: bool) -> CoreResult<Option<i64>> {
    let before = player.mpv_property("sid").ok().map(|s| s.trim().to_string());
    let mut was_selected = false;
    for path in remove {
        for (id, selected) in external_tracks(player, path) {
            was_selected |= selected;
            let _ = player.mpv_command(&["sub-remove", &id.to_string()]);
        }
    }
    player.mpv_command(&["sub-add", add, "auto", title])?;
    let id = find_track_id(player, add);
    log::debug!("subtitle track swap: sid before {before:?}, was selected {was_selected}, select new {select_new}, new id {id:?}");
    match (id, was_selected || select_new) {
        (Some(id), true) => {
            let _ = player.mpv_command(&["set", "sid", &id.to_string()]);
        }
        (_, false) => {
            // Back to what was there: the track of the file that was selected, or none.
            // Set without looking first: mpv may pick the new track a moment after `sub-add` returns, so what
            // `sid` says right now proves nothing.
            let restore = before.filter(|s| s != "auto").unwrap_or_else(|| "no".to_string());
            let _ = player.mpv_command(&["set", "sid", &restore]);
        }
        (None, true) => {}
    }
    Ok(id)
}

impl App {
    pub(super) fn speech_adding_track(&self) -> bool {
        self.speech.track.as_ref().is_some_and(|t| t.adding)
    }

    pub(super) fn speech_may_be_asking(&self) -> bool {
        self.speech.deleting || self.speech.run.as_ref().is_some_and(|r| r.phase == Phase::Preparing)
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
        self.speech.track.as_ref().and_then(|t| t.srt.file_stem()).map(|s| s.to_string_lossy().into_owned())
    }

    fn speech_run_is(&self, session: u64) -> bool {
        self.speech.run.as_ref().is_some_and(|r| r.session == session)
    }

    /// Subtitles can be generated for the loaded file: a local video with an audio stream of its
    /// own, and the TV is not playing it.
    fn can_generate_subtitles(&self) -> bool {
        let Some(info) = self.info.as_ref() else { return false };
        self.has_media
            && !self.loading
            && !self.win.audio
            && !self.cast_active()
            && info.duration > 0.0
            && logic::has_audio(&info.tracks)
            && self.speech.local
    }

    pub(super) fn speech_menu_state(&self) -> (SpeechMenu, bool) {
        let run = match self.speech.run.as_ref() {
            None => SpeechRun::Idle,
            Some(r) => match r.phase {
                Phase::Downloading(_) => SpeechRun::Downloading(r.percent),
                Phase::Preparing | Phase::Generating | Phase::Waiting => SpeechRun::Generating(r.percent),
            },
        };
        (SpeechMenu { run, language: self.settings.speech_language.clone() }, self.can_generate_subtitles())
    }

    /// The menu entry: start, or stop what runs.
    pub(super) fn speech_toggle(&mut self) {
        if self.speech.run.is_some() {
            self.speech_cancel(true);
        } else {
            self.speech_start();
        }
    }

    pub(super) fn speech_set_language(&mut self, language: Option<String>) {
        if self.settings.speech_language != language {
            self.settings.speech_language = language;
            self.commit_settings(false);
        }
    }

    fn speech_start(&mut self) {
        if !self.can_generate_subtitles() || self.shutting_down {
            return;
        }
        let Some(info) = self.info.as_ref() else { return };
        let audio_index = logic::audio_stream_index(&info.tracks, self.st.audio_track).unwrap_or(0);
        let Some(ffmpeg) = std::env::current_exe().ok().map(|exe| exe.with_file_name("ffmpeg.exe")) else { return };
        let session = self.speech.next_session;
        self.speech.next_session += 1;
        let handle = Handle::new();
        self.speech.position.store(self.st.position.to_bits(), Ordering::SeqCst);
        let feed_run = self.speech.feed.started();
        let config = worker::Config {
            session,
            owner: self.hwnd.0 as isize,
            events: Arc::clone(&self.events),
            media: PathBuf::from(&info.path),
            duration: info.duration,
            audio_index,
            ffmpeg,
            dirs: self.speech.dirs.clone(),
            choice: self.settings.speech_model,
            turbo_rtf: self.settings.speech_turbo_rtf,
            language: self.settings.speech_language.clone(),
            position: Arc::clone(&self.speech.position),
            stop: Arc::clone(&handle.stop),
            slot: Arc::clone(&handle.slot),
            feed: Arc::clone(&self.speech.feed),
            feed_run,
        };
        let path = info.path.clone();
        if let Err(e) = worker::spawn(config) {
            log::warn!("speech: cannot start the thread: {e}");
            self.speech.feed.ended(feed_run);
            self.osd(Osd::error(Key::SpeechErrorUnknown));
            return;
        }
        self.speech.run = Some(Run { session, path, audio_index, phase: Phase::Preparing, percent: 0, handle });
        self.osd(Key::OsdSpeechStarting);
    }

    /// Ends the run. `notice` shows that it was stopped.
    pub(super) fn speech_cancel(&mut self, notice: bool) {
        let Some(run) = self.speech.run.take() else { return };
        run.handle.cancel();
        if notice {
            let key = if matches!(run.phase, Phase::Downloading(_)) { Key::OsdSpeechDownloadCancelled } else { Key::OsdSpeechStopped };
            self.osd(key);
        }
    }

    /// A file was loaded: a run belongs to the file it started on; and generated subtitles from
    /// an earlier run are looked up once the audio track is known.
    pub(super) fn speech_loaded(&mut self, info: &MediaInfo) {
        if self.speech.run.as_ref().is_some_and(|r| r.path != info.path) {
            self.speech_cancel(false);
        }
        // A file that was just loaded has none of the tracks that were added to the one before (or to an
        // earlier load of this one): the track is added again when the next chunk arrives or the cache is found.
        if self.speech.track.as_ref().is_some_and(|t| t.path != info.path) {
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
            && info.kind == lanterna_core::formats::MediaKind::Video
            && logic::has_audio(&info.tracks)
            && self.speech.local;
        self.speech.check_for = lookup.then(|| info.path.clone());
    }

    /// The playback state changed: the recognizer follows the position; the generated subtitles follow
    /// another audio track when it is chosen (see [`Self::speech_audio_switched`]); a pending cache lookup
    /// starts once the audio track is known.
    pub(super) fn speech_state(&mut self) {
        if self.speech.run.is_some() {
            self.speech.position.store(self.st.position.to_bits(), Ordering::SeqCst);
        }
        let audio = self.info.as_ref().and_then(|i| logic::audio_stream_index(&i.tracks, self.st.audio_track));
        if audio.is_some() {
            let left = std::mem::replace(&mut self.speech.audio, audio);
            if let Some(left) = left.filter(|l| Some(*l) != audio) {
                self.speech_audio_switched(left);
            }
        }
        if self.speech.check_for.is_some() && self.st.audio_track.is_some() {
            let (Some(path), Some(info)) = (self.speech.check_for.take(), self.info.as_ref()) else { return };
            if path != info.path {
                return;
            }
            let Some(index) = logic::audio_stream_index(&info.tracks, self.st.audio_track) else { return };
            let (events, dirs, language) = (Arc::clone(&self.events), self.speech.dirs.clone(), self.settings.speech_language.clone());
            let spawned = std::thread::Builder::new().name("lanterna-speech-cache".into()).spawn(move || {
                worker::check_cache(&events, &dirs, Path::new(&path), &path, index, language.as_deref());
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
        let Some(info) = self.info.as_ref() else { return };
        let left_language = info.tracks.iter().filter(|t| t.kind == TrackKind::Audio && !t.external).nth(left as usize).and_then(|t| t.lang.clone());
        let shown_is_generated = self.speech_track_id().is_some() && self.speech_track_id() == self.st.subtitle_track;
        if !logic::follows_audio(shown_is_generated, self.speech.stream, self.speech.language.as_deref(), left, left_language.as_deref()) {
            return;
        }
        let Some(now) = logic::audio_stream_index(&info.tracks, self.st.audio_track) else { return };
        if self.speech.run.as_ref().is_some_and(|r| r.audio_index == now) || !self.can_generate_subtitles() {
            return;
        }
        log::info!("speech: the generated subtitles follow the audio from stream {left} to {now}");
        self.speech_cancel(false);
        self.speech_start();
    }

    /// Adds the generated subtitles to the file as a track, or replaces the track after it grew. mpv's own
    /// `sub-reload` drops the selection and the title of the track, so the track is removed and added again
    /// (see [`swap_track`]); it stays selected only if it was, and subtitles that were turned off stay off.
    /// The job does nothing when another file has been loaded by the time the player gets to it.
    fn speech_show_track(&mut self, srt: PathBuf, language: Option<String>, stream: Option<u32>, select: bool) {
        let title = self.speech.shown_entry(language, stream);
        let Some(path) = self.info.as_ref().map(|i| i.path.clone()) else { return };
        let mut remove: Vec<String> = Vec::new();
        // Only the first time the track goes into the player is it selected for the viewer; when it grows later,
        // the choice made meanwhile (another track, or none) stays.
        let select = select && !self.speech.track.as_ref().is_some_and(|t| t.path == path && t.loaded.is_some());
        if let Some(track) = self.speech.track.as_mut().filter(|t| t.path == path) {
            track.srt = srt.clone();
            if track.adding {
                track.reload = true;
                return;
            }
            remove.extend(track.loaded.iter().map(|p| p.to_string_lossy().into_owned()));
            track.adding = true;
            track.in_flight = Some(srt.clone());
        } else {
            self.speech.track = Some(GenTrack { path: path.clone(), srt: srt.clone(), loaded: None, in_flight: Some(srt.clone()), id: None, adding: true, reload: false });
        }
        let (events, file_session) = (Arc::clone(&self.events), crate::speech::file_session());
        self.engine.run("add generated subtitles", move |p| {
            if crate::speech::file_session() != file_session {
                return Ok(());
            }
            let file = srt.to_string_lossy().into_owned();
            remove.push(file.clone());
            let added = swap_track(p, &remove, &file, &title, select);
            let id = added.as_ref().ok().copied().flatten();
            events.push(CoreEvent::Speech(SpeechEvent::TrackAdded { path, file: file_session, id }));
            added.map(|_| ())
        });
    }

    pub(super) fn on_speech_event(&mut self, event: SpeechEvent) {
        match event {
            SpeechEvent::Phase { session, phase } if self.speech_run_is(session) => {
                let was_generating = self.speech.run.as_ref().is_some_and(|r| matches!(r.phase, Phase::Generating | Phase::Waiting));
                if let Some(run) = self.speech.run.as_mut() {
                    run.phase = phase;
                    if matches!(phase, Phase::Preparing | Phase::Downloading(_)) || (phase == Phase::Generating && !was_generating && run.percent == 100) {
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
            SpeechEvent::Track { session, srt, language } if self.speech_run_is(session) => {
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
            SpeechEvent::Cached { path, srt, language, audio_index } => {
                let current = self.info.as_ref().is_some_and(|i| i.path == path);
                if current && self.speech.run.is_none() {
                    let select = self.st.subtitle_track.is_none() && self.settings.subtitle_mode != SubtitleMode::Off;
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
                match result {
                    Some(true) => self.osd(Key::OsdSpeechDeleted),
                    Some(false) => self.osd(Osd::error(Key::OsdSpeechDeleteFailed)),
                    None => {}
                }
                self.commit_settings(true);
            }
            // Events of a run that is over.
            _ => {}
        }
    }

    /// Bytes the speech models use on the disk.
    pub(super) fn speech_space(&self) -> u64 {
        catalog::space_used(&self.speech.dirs.models)
    }

    /// The Delete button of the settings: asks, then removes the models. Refused while a run uses them.
    pub(super) fn speech_delete_models(&mut self) {
        if logic::models_busy(self.speech.run.as_ref().map(|r| r.phase), self.translate.phase()) {
            self.osd(Osd::warning(Key::SpeechDeleteBusy));
            return;
        }
        // A run that only waits (for the playback, for the text) goes away with its server.
        self.speech_cancel(false);
        self.translate_cancel(false);
        if self.speech.deleting {
            return;
        }
        self.speech.deleting = true;
        let text = strings::text_with(Key::SpeechDeleteConfirm, &[("size", &logic::megabytes(self.speech_space()).to_string())]);
        let (events, owner, root) = (Arc::clone(&self.events), self.hwnd.0 as isize, self.speech.dirs.models.clone());
        let spawned = std::thread::Builder::new().name("lanterna-speech-delete".into()).spawn(move || {
            let result = dialogs::ask(HWND(owner as *mut _), &text, Buttons::YesNo).then(|| {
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
    pub(super) fn speech_shutdown(&mut self) {
        self.speech_cancel(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::Part;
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
    fn the_language_follows_the_entry_shown_not_the_one_before() {
        strings::set_language(Lang::En);
        let dir = std::env::temp_dir();
        let mut ui = SpeechUi::new(Dirs { models: dir.clone(), subtitles: dir.clone(), data: dir });
        // The cache of the Italian audio track is shown when the file opens.
        assert_eq!(ui.shown_entry(Some("it".into()), Some(0)), "Generated (Italian)");
        // The audio track is changed to English and generated: its new entry has no language yet.
        assert_eq!(ui.shown_entry(None, Some(1)), "Generated");
        assert_eq!(ui.language, None, "the Italian of the other entry would hide the translation into Italian");
        assert_eq!(ui.shown_entry(Some("en".into()), Some(1)), "Generated (English)");
    }

    #[test]
    fn every_failure_has_its_own_message() {
        let all = [Fail::Network, Fail::Corrupt, Fail::Disk, Fail::Extract, Fail::Unavailable, Fail::Engine, Fail::MissingFfmpeg, Fail::Unknown];
        let keys: Vec<_> = all.iter().map(|f| failure_key(*f) as usize).collect();
        let mut unique = keys.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), keys.len());
    }

    #[test]
    fn the_progress_message_names_the_part_being_downloaded() {
        strings::set_language(Lang::En);
        assert_eq!(Osd::SpeechDownload(Part::Engine, 42).text(), "Downloading speech engine… 42%");
        assert_eq!(Osd::SpeechDownload(Part::Model, 7).text(), "Downloading speech model… 7%");
    }
}
