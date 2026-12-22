//! The second subtitle and the audio alignment of the subtitles: what the menus ask for, the
//! background worker, and what the person sees while it runs.

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::Instant;

use lanterna_core::TrackKind;
use lanterna_core::media::tracks::sync::{
    Correction, Progress, Refusal, SyncError, SyncRequest, Synced,
};
use lanterna_core::speech::source::{audio_stream_index, is_image_codec};

use crate::app::controller::Raw;
use crate::app::state::Inner;
use crate::i18n::{self, Key};
use crate::menus::{SecondaryMenu, SyncMenu};
use crate::theme;

/// The alignment that runs, if one does.
#[derive(Default)]
pub(crate) struct SubtitleSyncUi {
    job: Option<Job>,
}

struct Job {
    stop: Arc<AtomicBool>,
    progress: u8,
}

/// What the alignment worker and the player report back to the main loop.
#[derive(Debug, Clone)]
pub(crate) enum Event {
    Progress(Arc<AtomicBool>, u8),
    Ready(Arc<AtomicBool>, SyncRequest, Synced),
    Failed(Arc<AtomicBool>, SyncError),
    Applied(Arc<AtomicBool>, Result<(Correction, bool), SyncError>),
    /// The file's path and load, and whether the original subtitles came back.
    Undone(String, Instant, bool),
}

/// The text of the persistent indicator and of the notice that stands in for it.
fn sync_progress(percent: u8) -> String {
    i18n::text_with(
        Key::SubtitleSyncProgress,
        &[("percent", &percent.to_string())],
    )
}

impl Inner {
    /// The second subtitle, for the menus and the gear panel.
    pub(crate) fn secondary_menu_state(&self) -> SecondaryMenu {
        let prefs = self.controller.subtitle_preferences();
        let tracks = self.controller.tracks();
        let original = self.translation_original().filter(|&id| {
            tracks
                .iter()
                .any(|t| t.kind == TrackKind::Subtitle && t.id == id)
        });
        SecondaryMenu {
            current: self.controller.state().secondary_subtitle_track,
            original,
            delay: prefs.secondary_delay.unwrap_or_default(),
            position: prefs.secondary_position,
        }
    }

    pub(crate) fn subtitle_sync_menu_state(&self) -> SyncMenu {
        SyncMenu {
            enabled: self.can_sync_subtitles(),
            progress: self.sync.borrow().job.as_ref().map(|job| job.progress),
            undo: self.controller.subtitle_preferences().can_undo_sync(),
        }
    }

    /// The indicator text while an alignment runs.
    pub(crate) fn subtitle_sync_status(&self) -> Option<String> {
        self.sync
            .borrow()
            .job
            .as_ref()
            .map(|job| sync_progress(job.progress))
    }

    fn can_sync_subtitles(&self) -> bool {
        if !self.profile().subtitles || self.s.borrow().loading > 0 || self.cast_active() {
            return false;
        }
        let Some(info) = self.controller.media() else {
            return false;
        };
        let st = self.controller.state();
        !info.insta360_preview
            && Path::new(&info.path).is_absolute()
            && audio_stream_index(&info.tracks, st.audio_track).is_some()
            && info.tracks.iter().any(|track| {
                track.kind == TrackKind::Subtitle
                    && Some(track.id) == st.subtitle_track
                    && !is_image_codec(track.codec.as_deref())
            })
    }

    /// Shows the progress in the bar's working pill, or as a notice when the pill is hidden.
    fn show_sync_progress(self: &Rc<Self>, percent: u8) {
        self.sync_working();
        if !self.working_pill_visible() {
            self.osd(move || sync_progress(percent), theme::OSD_HOLD);
        }
    }

    /// Selects the second subtitle, or turns it off.
    pub(crate) fn pick_secondary(self: &Rc<Self>, id: Option<i64>) -> bool {
        if let Some(id) = id
            && !self
                .controller
                .tracks()
                .iter()
                .any(|t| t.kind == TrackKind::Subtitle && t.id == id)
        {
            return false;
        }
        self.s.borrow_mut().last_secondary_subtitle = None;
        self.controller.select_secondary(id);
        true
    }

    /// Shows the original of the selected translation as the second subtitle, or hides it.
    pub(crate) fn toggle_original_subtitle(self: &Rc<Self>) {
        let Some(original) = self.secondary_menu_state().original else {
            return;
        };
        let shown = self.controller.state().secondary_subtitle_track == Some(original);
        self.controller
            .select_secondary((!shown).then_some(original));
    }

    /// Starts the alignment, or cancels the one that runs.
    pub(crate) fn toggle_subtitle_sync(self: &Rc<Self>) {
        if self.sync.borrow().job.is_some() {
            self.cancel_subtitle_sync(true);
            return;
        }
        if !self.can_sync_subtitles() || self.controller.subtitle_preferences().can_undo_sync() {
            return;
        }
        let Some(info) = self.controller.media() else {
            return;
        };
        let Some(ffmpeg) = crate::cast::find_ffmpeg() else {
            self.osd_error(|| i18n::text(Key::SpeechErrorFfmpeg).to_owned());
            return;
        };
        let path = info.path;
        let cache = self.speech.borrow().dirs().subtitles.join("sync");
        let stop = Arc::new(AtomicBool::new(false));
        self.sync.borrow_mut().job = Some(Job {
            stop: Arc::clone(&stop),
            progress: 0,
        });
        log::info!("subtitle sync: started");
        self.show_sync_progress(0);
        let bridge = self.controller.bridge();
        self.controller
            .on_player("prepare subtitle sync", move |p| {
                let notify = |event| bridge.push(Raw::SubtitleSync(event));
                let request = match p.prepare_subtitle_sync(&path, cache) {
                    Ok(Some(request)) => request,
                    result => {
                        if let Err(e) = result {
                            log::warn!("subtitle sync preparation: {e}");
                        }
                        notify(Event::Failed(stop, Refusal::TracksChanged.into()));
                        return;
                    }
                };
                let worker_bridge = Arc::clone(&bridge);
                let worker_stop = Arc::clone(&stop);
                let worker = std::thread::Builder::new()
                    .name("lanterna-subtitle-sync".into())
                    .spawn(move || {
                        let progress: Progress = Arc::new({
                            let stop = Arc::clone(&worker_stop);
                            let bridge = Arc::clone(&worker_bridge);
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
                                    bridge.push(Raw::SubtitleSync(Event::Progress(
                                        Arc::clone(&stop),
                                        percent,
                                    )));
                                }
                            }
                        });
                        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            request.run(&ffmpeg, &worker_stop, &progress)
                        }));
                        let result = run
                            .unwrap_or_else(|_| Err(SyncError::Failed("worker panicked".into())));
                        let event = match result {
                            Ok(synced) => Event::Ready(worker_stop, request, synced),
                            Err(error) => Event::Failed(worker_stop, error),
                        };
                        worker_bridge.push(Raw::SubtitleSync(event));
                    });
                if let Err(e) = worker {
                    notify(Event::Failed(stop, SyncError::Failed(e.to_string())));
                }
            });
    }

    /// Stops the alignment that runs, if any; `announce` says so.
    pub(crate) fn cancel_subtitle_sync(self: &Rc<Self>, announce: bool) {
        let job = self.sync.borrow_mut().job.take();
        if let Some(job) = job {
            job.stop.store(true, Ordering::Relaxed);
            self.sync_working();
            if announce {
                self.osd(
                    || i18n::text(Key::SubtitleSyncCancelled).to_owned(),
                    theme::OSD_HOLD,
                );
            }
        }
    }

    /// Goes back to the subtitles as they were before the alignment.
    pub(crate) fn undo_subtitle_sync(self: &Rc<Self>) {
        self.speech_tell(crate::speech::Input::UserChoseSubtitle);
        let Some((path, load)) = self.controller.media().map(|m| (m.path, m.loaded_at)) else {
            return;
        };
        let bridge = self.controller.bridge();
        self.controller.on_subtitles(move |p| {
            let undone = match p.undo_subtitle_sync() {
                Ok(undone) => undone,
                Err(e) => {
                    log::warn!("undo subtitle sync: {e}");
                    false
                }
            };
            bridge.push(Raw::SubtitleSync(Event::Undone(path, load, undone)));
            Ok(())
        });
    }

    fn active_subtitle_sync(&self, stop: &Arc<AtomicBool>) -> bool {
        self.sync
            .borrow()
            .job
            .as_ref()
            .is_some_and(|job| Arc::ptr_eq(&job.stop, stop))
    }

    pub(crate) fn on_subtitle_sync_event(self: &Rc<Self>, event: Event) {
        match event {
            Event::Progress(stop, percent) if self.active_subtitle_sync(&stop) => {
                if let Some(job) = self.sync.borrow_mut().job.as_mut() {
                    job.progress = percent;
                }
                self.show_sync_progress(percent);
            }
            Event::Ready(stop, request, synced) if self.active_subtitle_sync(&stop) => {
                self.speech_tell(crate::speech::Input::UserChoseSubtitle);
                let bridge = self.controller.bridge();
                self.controller
                    .on_player("apply synchronized subtitles", move |p| {
                        let result = (synced.correction, synced.loses_styling);
                        let title = i18n::text(Key::SubtitleSyncTrack).to_string();
                        let applied = match p.apply_subtitle_sync(&request, synced, title, &stop) {
                            Ok(true) => Ok(result),
                            Ok(false) => Err(Refusal::TracksChanged.into()),
                            Err(e) => Err(SyncError::Failed(e.to_string())),
                        };
                        bridge.push(Raw::SubtitleSync(Event::Applied(stop, applied)));
                    });
            }
            Event::Failed(stop, error) if self.active_subtitle_sync(&stop) => {
                self.sync.borrow_mut().job = None;
                self.sync_working();
                self.subtitle_sync_refused(&error);
            }
            Event::Applied(stop, applied) if self.active_subtitle_sync(&stop) => {
                self.sync.borrow_mut().job = None;
                self.sync_working();
                match applied {
                    Ok((correction, loses_styling)) => {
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
                        let shift = correction.shift_ms;
                        self.osd(
                            move || {
                                let mut message =
                                    i18n::text_with(key, &[("value", &i18n::delay_ms(shift))]);
                                if loses_styling {
                                    message.push('\n');
                                    message.push_str(i18n::text(Key::SubtitleSyncStyleLost));
                                }
                                message
                            },
                            theme::OSD_HOLD,
                        );
                    }
                    Err(error) => self.subtitle_sync_refused(&error),
                }
            }
            Event::Undone(path, load, undone)
                if self
                    .controller
                    .media()
                    .is_some_and(|m| m.path == path && m.loaded_at == load) =>
            {
                if undone {
                    self.refresh_subtitle_sync_preferences();
                    self.osd(
                        || i18n::text(Key::SubtitleSyncUndone).to_owned(),
                        theme::OSD_HOLD,
                    );
                } else {
                    self.osd_warning(|| i18n::text(Key::SubtitleSyncFailed).to_owned());
                }
            }
            // A run cancelled after its result went to the player may still have been applied:
            // read what the core holds so the menu offers Undo.
            Event::Applied(_, Ok(_)) => self.refresh_subtitle_sync_preferences(),
            _ => {}
        }
    }

    fn refresh_subtitle_sync_preferences(&self) {
        self.controller.read_subtitle_preferences();
        if let Some(info) = self.controller.media() {
            self.controller.read_file_preferences(info.path);
        }
    }

    fn subtitle_sync_refused(self: &Rc<Self>, error: &SyncError) {
        log::warn!("subtitle sync: refused, {error}");
        let reason = match error {
            SyncError::Refused(Refusal::NoSpeech) => Key::SubtitleSyncNoSpeech,
            SyncError::Refused(Refusal::CueRange) => Key::SubtitleSyncCueRange,
            SyncError::Refused(Refusal::PoorMatch) => Key::SubtitleSyncPoorMatch,
            SyncError::Refused(Refusal::TracksChanged) => Key::SubtitleSyncTracksChanged,
            _ => Key::SubtitleSyncReadFailed,
        };
        self.osd_warning(move || {
            i18n::text_with(Key::SubtitleSyncRefused, &[("reason", i18n::text(reason))])
        });
    }
}
