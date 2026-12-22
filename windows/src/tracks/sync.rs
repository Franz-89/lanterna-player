//! Windows subtitle menu actions and the background alignment worker.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::Instant;

use lanterna_core::library::resume::SubtitlePrefs;
use lanterna_core::media::tracks::sync::{
    Correction, Progress, Refusal, SyncError, SyncRequest, Synced,
};
use lanterna_core::speech::source::{audio_stream_index, is_image_codec};
use lanterna_core::{Player, TrackKind};

use crate::app::App;
use crate::controls::osd::Osd;
use crate::menus::menu::{SecondaryMenu, SyncMenu, delay_millis};
use crate::strings::{self, Key};
use crate::video::engine::{CoreEvent, Events};

#[derive(Default)]
pub(crate) struct SubtitleUi {
    pub(crate) prefs: SubtitlePrefs,
    pub(crate) menu_file: Option<Instant>,
    job: Option<Job>,
}

struct Job {
    stop: Arc<AtomicBool>,
    progress: u8,
}

#[derive(Debug, Clone)]
pub(crate) enum Event {
    Preferences { load: Instant, prefs: SubtitlePrefs },
    Progress(Arc<AtomicBool>, u8),
    Ready(Arc<AtomicBool>, SyncRequest, Synced),
    Failed(Arc<AtomicBool>, SyncError),
    Applied(Arc<AtomicBool>, Result<(Correction, bool), SyncError>),
    Undone(Instant, bool),
}

fn notify(events: &Events, event: Event) {
    events.push(CoreEvent::SubtitleSync(event));
}

impl App {
    fn subtitle_load(&self) -> Option<Instant> {
        self.info.as_ref().map(|info| info.loaded_at)
    }

    pub(crate) fn subtitle_menu_is_current(&self) -> bool {
        self.has_media
            && !self.loading
            && self.profile.subtitles
            && self.subtitle_load().is_some()
            && self.subtitle_load() == self.subtitle_sync.menu_file
    }

    pub(crate) fn secondary_menu_state(&self) -> SecondaryMenu {
        let prefs = &self.subtitle_sync.prefs;
        let original = self.translation_original().filter(|&id| {
            self.info.as_ref().is_some_and(|info| {
                info.tracks
                    .iter()
                    .any(|t| t.kind == TrackKind::Subtitle && t.id == id)
            })
        });
        SecondaryMenu {
            current: self.st.secondary_subtitle_track,
            original,
            delay: prefs.secondary_delay.unwrap_or_default(),
            position: prefs.secondary_position,
        }
    }

    pub(crate) fn subtitle_sync_menu_state(&self) -> SyncMenu {
        SyncMenu {
            enabled: self.can_sync_subtitles(),
            progress: self.subtitle_sync.job.as_ref().map(|job| job.progress),
            undo: self.subtitle_sync.prefs.can_undo_sync(),
        }
    }

    pub(crate) fn subtitle_sync_status(&self) -> Option<String> {
        self.subtitle_sync
            .job
            .as_ref()
            .map(|job| sync_progress(job.progress))
    }

    /// Shows the progress in the bar's working pill, or as a notice when the pill is hidden.
    fn show_sync_progress(&mut self, percent: u8) {
        self.sync_working();
        if self.ui.as_ref().is_none_or(|ui| !ui.working_visible()) {
            self.osd(Osd::Message(sync_progress(percent)));
        }
    }

    fn can_sync_subtitles(&self) -> bool {
        self.profile.subtitles
            && !self.loading
            && !self.cast_active()
            && self.info.as_ref().is_some_and(|info| {
                !info.insta360_preview
                    && Path::new(&info.path).is_absolute()
                    && audio_stream_index(&info.tracks, self.st.audio_track).is_some()
                    && info.tracks.iter().any(|track| {
                        track.kind == TrackKind::Subtitle
                            && Some(track.id) == self.st.subtitle_track
                            && !is_image_codec(track.codec.as_deref())
                    })
            })
    }

    fn subtitle_control(
        &self,
        apply: impl FnOnce(&Player) -> lanterna_core::Result<()> + Send + 'static,
    ) {
        let Some(info) = self.info.as_ref() else {
            return;
        };
        let (load, path, events) = (info.loaded_at, info.path.clone(), Arc::clone(&self.events));
        self.engine.run("subtitle preferences", move |p| {
            if events.matches_load(p, load, &path) {
                apply(p)?;
                notify(
                    &events,
                    Event::Preferences {
                        load,
                        prefs: p.subtitle_preferences(),
                    },
                );
            }
            Ok(())
        });
    }

    pub(crate) fn read_subtitle_preferences(&self) {
        self.subtitle_control(|_| Ok(()));
    }

    pub(crate) fn select_secondary(&self, id: Option<i64>) {
        self.subtitle_control(move |p| p.select_secondary_subtitle(id));
    }

    pub(crate) fn change_secondary_delay(&self, step: Option<i64>) {
        self.subtitle_control(move |p| {
            let delay = p.subtitle_preferences().secondary_delay.unwrap_or_default();
            let ms = step.map_or(0, |step| delay_millis(delay).saturating_add(step));
            p.set_secondary_subtitle_delay(ms as f64 / 1000.0)
        });
    }

    pub(crate) fn change_secondary_position(&self, position: u8) {
        self.subtitle_control(move |p| p.set_secondary_subtitle_position(position));
    }

    pub(crate) fn toggle_subtitle_sync(&mut self) {
        if self.subtitle_sync.job.is_some() {
            self.cancel_subtitle_sync(true);
            return;
        }
        if !self.can_sync_subtitles() || self.subtitle_sync.prefs.can_undo_sync() {
            return;
        }
        let Some(info) = self.info.as_ref() else {
            return;
        };
        let Some(ffmpeg) = crate::speech::procs::bundled_ffmpeg().filter(|p| p.is_file()) else {
            self.osd(Osd::error(Key::SpeechErrorFfmpeg));
            return;
        };
        let path = info.path.clone();
        let cache = self.speech.dirs().subtitles.join("sync");
        let stop = Arc::new(AtomicBool::new(false));
        self.subtitle_sync.job = Some(Job {
            stop: Arc::clone(&stop),
            progress: 0,
        });
        log::info!("subtitle sync: started");
        self.show_sync_progress(0);
        let events = Arc::clone(&self.events);
        self.engine.run("prepare subtitle sync", move |p| {
            let request = match p.prepare_subtitle_sync(&path, cache) {
                Ok(Some(request)) => request,
                result => {
                    if let Err(e) = result {
                        log::warn!("subtitle sync preparation: {e}");
                    }
                    notify(&events, Event::Failed(stop, Refusal::TracksChanged.into()));
                    return Ok(());
                }
            };
            let worker_events = Arc::clone(&events);
            let worker_stop = Arc::clone(&stop);
            let worker = std::thread::Builder::new()
                .name("lanterna-subtitle-sync".into())
                .spawn(move || {
                    let progress: Progress = Arc::new({
                        let stop = Arc::clone(&worker_stop);
                        let events = Arc::clone(&worker_events);
                        let last = AtomicU8::new(0);
                        move |percent| {
                            let percent = if percent < 20 {
                                percent / 2 * 2
                            } else {
                                percent / 5 * 5
                            };
                            if !stop.load(Ordering::Relaxed)
                                && percent > last.fetch_max(percent, Ordering::Relaxed)
                            {
                                notify(&events, Event::Progress(Arc::clone(&stop), percent));
                            }
                        }
                    });
                    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        request.run(&ffmpeg, &worker_stop, &progress)
                    }));
                    let result =
                        run.unwrap_or_else(|_| Err(SyncError::Failed("worker panicked".into())));
                    let event = match result {
                        Ok(synced) => Event::Ready(worker_stop, request, synced),
                        Err(error) => Event::Failed(worker_stop, error),
                    };
                    notify(&worker_events, event);
                });
            if let Err(e) = worker {
                notify(
                    &events,
                    Event::Failed(stop, SyncError::Failed(e.to_string())),
                );
            }
            Ok(())
        });
    }

    pub(crate) fn cancel_subtitle_sync(&mut self, announce: bool) {
        if let Some(job) = self.subtitle_sync.job.take() {
            job.stop.store(true, Ordering::Relaxed);
            if announce {
                self.osd(Key::SubtitleSyncCancelled);
            }
        }
    }

    pub(crate) fn undo_subtitle_sync(&mut self) {
        self.speech_tell(crate::speech::Input::UserChoseSubtitle);
        let Some(load) = self.subtitle_load() else {
            return;
        };
        let events = Arc::clone(&self.events);
        self.subtitle_control(move |p| {
            let undone = match p.undo_subtitle_sync() {
                Ok(undone) => undone,
                Err(e) => {
                    log::warn!("undo subtitle sync: {e}");
                    false
                }
            };
            notify(&events, Event::Undone(load, undone));
            Ok(())
        });
    }

    fn active_subtitle_sync(&self, stop: &Arc<AtomicBool>) -> bool {
        self.subtitle_sync
            .job
            .as_ref()
            .is_some_and(|job| Arc::ptr_eq(&job.stop, stop))
    }

    pub(crate) fn on_subtitle_sync_event(&mut self, event: Event) {
        match event {
            Event::Preferences { load, prefs } if Some(load) == self.subtitle_load() => {
                self.subtitle_sync.prefs = prefs;
            }
            Event::Progress(stop, percent) if self.active_subtitle_sync(&stop) => {
                if let Some(job) = self.subtitle_sync.job.as_mut() {
                    job.progress = percent;
                }
                self.show_sync_progress(percent);
            }
            Event::Ready(stop, request, synced) if self.active_subtitle_sync(&stop) => {
                self.speech_tell(crate::speech::Input::UserChoseSubtitle);
                let events = Arc::clone(&self.events);
                let title = strings::text(Key::SubtitleSyncTrack).to_string();
                self.engine.run("apply synchronized subtitles", move |p| {
                    let result = (synced.correction, synced.loses_styling);
                    let applied = match p.apply_subtitle_sync(&request, synced, title, &stop) {
                        Ok(true) => Ok(result),
                        Ok(false) => Err(Refusal::TracksChanged.into()),
                        Err(e) => Err(SyncError::Failed(e.to_string())),
                    };
                    notify(&events, Event::Applied(stop, applied));
                    Ok(())
                });
            }
            Event::Failed(stop, error) if self.active_subtitle_sync(&stop) => {
                self.subtitle_sync.job = None;
                self.subtitle_sync_refused(&error);
            }
            Event::Applied(stop, correction) if self.active_subtitle_sync(&stop) => {
                self.subtitle_sync.job = None;
                if let Ok((correction, loses_styling)) = correction {
                    log::info!(
                        "subtitle sync: done, offset {} ms, ratio {:.6}",
                        correction.shift_ms,
                        correction.ratio
                    );
                    self.refresh_subtitle_sync_preferences();
                    let key = if correction.variable {
                        Key::SubtitleSyncVariable
                    } else {
                        Key::SubtitleSyncShifted
                    };
                    let mut message = strings::text_with(
                        key,
                        &[("value", &strings::delay_ms(correction.shift_ms))],
                    );
                    if loses_styling {
                        message.push('\n');
                        message.push_str(strings::text(Key::SubtitleSyncStyleLost));
                    }
                    self.osd(Osd::Message(message));
                } else if let Err(error) = correction {
                    self.subtitle_sync_refused(&error);
                }
            }
            Event::Undone(load, undone) if Some(load) == self.subtitle_load() => {
                if undone {
                    self.refresh_subtitle_sync_preferences();
                    self.osd(Key::SubtitleSyncUndone);
                } else {
                    self.osd(Osd::warning(Key::SubtitleSyncFailed));
                }
            }
            _ => {}
        }
    }

    fn refresh_subtitle_sync_preferences(&self) {
        self.read_subtitle_preferences();
        if let Some(info) = self.info.as_ref() {
            self.read_file_preferences(info.path.clone());
        }
    }

    fn subtitle_sync_refused(&mut self, error: &SyncError) {
        log::warn!("subtitle sync: refused, {error}");
        let reason = match error {
            SyncError::Refused(Refusal::NoSpeech) => Key::SubtitleSyncNoSpeech,
            SyncError::Refused(Refusal::CueRange) => Key::SubtitleSyncCueRange,
            SyncError::Refused(Refusal::PoorMatch) => Key::SubtitleSyncPoorMatch,
            SyncError::Refused(Refusal::TracksChanged) => Key::SubtitleSyncTracksChanged,
            _ => Key::SubtitleSyncReadFailed,
        };
        let message = strings::text_with(
            Key::SubtitleSyncRefused,
            &[("reason", strings::text(reason))],
        );
        self.osd(Osd::warning(Osd::Message(message)));
    }
}

fn sync_progress(percent: u8) -> String {
    strings::text_with(
        Key::SubtitleSyncProgress,
        &[("percent", &percent.to_string())],
    )
}
