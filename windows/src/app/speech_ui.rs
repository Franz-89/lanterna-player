//! Generated subtitles on the application side: the menu entry, the run (its thread lives in
//! `speech/`), the track in mpv and the settings rows. Everything here is quick; the recognizer
//! and the downloads run on their own threads and only send events.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use lanterna_core::speech::catalog;
use lanterna_core::{MediaInfo, Player, SubtitleMode};

use super::{App, Osd};
use crate::dialogs::{self, Buttons};
use crate::engine::CoreEvent;
use crate::menu::{SpeechMenu, SpeechRun};
use crate::speech::logic;
use crate::speech::worker::{self, Handle};
use crate::speech::{Dirs, Fail, Outcome, Phase, SpeechEvent};
use crate::strings::{self, Key};
use crate::theme;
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
    srt: PathBuf,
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
    /// The file whose cache is looked up as soon as its audio track is known.
    check_for: Option<String>,
    /// The delete dialog is open.
    deleting: bool,
}

impl SpeechUi {
    pub(super) fn new(dirs: Dirs) -> SpeechUi {
        SpeechUi {
            dirs,
            run: None,
            next_session: 1,
            position: Arc::new(AtomicU64::new(0f64.to_bits())),
            track: None,
            language: None,
            check_for: None,
            deleting: false,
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

/// The id mpv gave the external subtitle `path`, read from its track list.
fn find_track_id(player: &Player, path: &str) -> Option<i64> {
    let count: usize = player.mpv_property("track-list/count").ok()?.trim().parse().ok()?;
    (0..count).find_map(|i| {
        let property = |name: &str| player.mpv_property(&format!("track-list/{i}/{name}")).ok();
        if property("type")? != "sub" || property("external-filename")? != path {
            return None;
        }
        property("id")?.trim().parse().ok()
    })
}

impl App {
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
            && logic::is_local_file(&info.path)
    }

    pub(super) fn speech_menu_state(&self) -> (SpeechMenu, bool) {
        let run = match self.speech.run.as_ref() {
            None => SpeechRun::Idle,
            Some(r) => match r.phase {
                Phase::Downloading(_) => SpeechRun::Downloading(r.percent),
                Phase::Preparing | Phase::Generating => SpeechRun::Generating(r.percent),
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
        };
        let path = info.path.clone();
        if let Err(e) = worker::spawn(config) {
            log::warn!("speech: cannot start the thread: {e}");
            self.osd_for(Key::SpeechErrorUnknown, theme::OSD_HOLD_ERROR);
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
        if self.speech.track.as_ref().is_some_and(|t| t.path != info.path) {
            self.speech.track = None;
            self.speech.language = None;
        }
        // The folder only exists once the feature was used: no thread and no disk access otherwise.
        let lookup = self.speech.run.is_none()
            && !self.opts.measure
            && info.kind == lanterna_core::formats::MediaKind::Video
            && logic::has_audio(&info.tracks)
            && logic::is_local_file(&info.path)
            && self.speech.dirs.subtitles.is_dir();
        self.speech.check_for = lookup.then(|| info.path.clone());
    }

    /// The playback state changed: the recognizer follows the position; a run ends when another
    /// audio track is chosen; a pending cache lookup starts once the audio track is known.
    pub(super) fn speech_state(&mut self) {
        if let Some(run) = self.speech.run.as_ref() {
            self.speech.position.store(self.st.position.to_bits(), Ordering::SeqCst);
            let index = self.info.as_ref().and_then(|i| logic::audio_stream_index(&i.tracks, self.st.audio_track));
            if self.st.audio_track.is_some() && index.is_some() && index != Some(run.audio_index) {
                self.speech_cancel(true);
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

    /// Adds the generated subtitles to the file as a track, or replaces the track after it grew. mpv's own
    /// `sub-reload` drops the selection and the title of the track, so the track is removed and added again,
    /// and selected again only when it was the selected one.
    fn speech_show_track(&mut self, srt: PathBuf, language: Option<String>, select: bool) {
        if language.is_some() {
            self.speech.language = language.clone();
        }
        let Some(path) = self.info.as_ref().map(|i| i.path.clone()) else { return };
        let mut old_id = None;
        if let Some(track) = self.speech.track.as_mut().filter(|t| t.path == path && t.srt == srt) {
            if track.adding {
                track.reload = true;
                return;
            }
            old_id = track.id;
            track.adding = true;
        } else {
            self.speech.track = Some(GenTrack { path: path.clone(), srt: srt.clone(), id: None, adding: true, reload: false });
        }
        let title = track_title(language.as_deref());
        let events = Arc::clone(&self.events);
        self.engine.run("add generated subtitles", move |p| {
            let selected = match old_id {
                Some(id) => p.mpv_property("sid").is_ok_and(|sid| sid.trim() == id.to_string()),
                None => select,
            };
            if let Some(id) = old_id {
                let _ = p.mpv_command(&["sub-remove", &id.to_string()]);
            }
            let file = srt.to_string_lossy().into_owned();
            let added = p.mpv_command(&["sub-add", &file, if selected { "select" } else { "auto" }, &title]);
            let id = added.as_ref().ok().and_then(|()| find_track_id(p, &file));
            events.push(CoreEvent::Speech(SpeechEvent::TrackAdded { path, id }));
            added
        });
    }

    pub(super) fn on_speech_event(&mut self, event: SpeechEvent) {
        match event {
            SpeechEvent::Phase { session, phase } if self.speech_run_is(session) => {
                let was_generating = self.speech.run.as_ref().is_some_and(|r| r.phase == Phase::Generating);
                if let Some(run) = self.speech.run.as_mut() {
                    run.phase = phase;
                    if phase != Phase::Generating || !was_generating {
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
                self.speech_show_track(srt, language, true);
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
                    Outcome::Failed(fail) => self.osd_for(failure_key(fail), theme::OSD_HOLD_ERROR),
                    Outcome::Cancelled | Outcome::Declined => {}
                }
            }
            SpeechEvent::Cached { path, srt, language } => {
                let current = self.info.as_ref().is_some_and(|i| i.path == path);
                if current && self.speech.run.is_none() {
                    let select = self.st.subtitle_track.is_none() && self.settings.subtitle_mode != SubtitleMode::Off;
                    self.speech_show_track(srt, language, select);
                }
            }
            SpeechEvent::TrackAdded { path, id } => {
                let again = match self.speech.track.as_mut().filter(|t| t.path == path) {
                    Some(track) => {
                        track.adding = false;
                        track.id = id;
                        std::mem::take(&mut track.reload) && id.is_some()
                    }
                    None => false,
                };
                // The file grew while the track was being replaced.
                if let (true, Some(track)) = (again, self.speech.track.as_ref()) {
                    let srt = track.srt.clone();
                    let language = self.speech.language.clone();
                    self.speech_show_track(srt, language, false);
                }
            }
            SpeechEvent::ModelsDeleted(result) => {
                self.speech.deleting = false;
                match result {
                    Some(true) => self.osd(Key::OsdSpeechDeleted),
                    Some(false) => self.osd_for(Key::OsdSpeechDeleteFailed, theme::OSD_HOLD_ERROR),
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
        if self.speech.run.is_some() {
            self.osd(Key::SpeechDeleteBusy);
            return;
        }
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
