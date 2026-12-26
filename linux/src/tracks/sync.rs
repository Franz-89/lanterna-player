//! The second subtitle and the audio alignment of the subtitles: what the menus ask for, the
//! background worker, and what the person sees while it runs.

use std::rc::Rc;
use std::time::Instant;

use lanterna_core::TrackKind;
use lanterna_core::media::tracks::sync::{
    StartError, SyncEvent, SyncFacts, SyncFailure, SyncJob, SyncOutcome, SyncRunner,
    can_sync_subtitles,
};

use crate::app::controller::Raw;
use crate::app::state::Inner;
use crate::i18n::{self, Key};
use crate::menus::{SecondaryMenu, SyncMenu};
use crate::theme;

/// The alignment that runs, if one does.
#[derive(Default)]
pub(crate) struct SubtitleSyncUi {
    runner: SyncRunner,
}

/// What the alignment worker and the player report back to the main loop.
#[derive(Debug, Clone)]
pub(crate) enum Event {
    Sync(SyncEvent),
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
            progress: self.sync.borrow().runner.progress(),
            undo: self.controller.subtitle_preferences().can_undo_sync(),
        }
    }

    /// The indicator text while an alignment runs.
    pub(crate) fn subtitle_sync_status(&self) -> Option<String> {
        self.sync.borrow().runner.progress().map(sync_progress)
    }

    fn can_sync_subtitles(&self) -> bool {
        if !self.profile().subtitles || self.s.borrow().loading > 0 || self.cast_active() {
            return false;
        }
        let Some(info) = self.controller.media() else {
            return false;
        };
        let st = self.controller.state();
        can_sync_subtitles(&SyncFacts {
            path: &info.path,
            tracks: &info.tracks,
            audio_track: st.audio_track,
            subtitle_track: st.subtitle_track,
            insta360_preview: info.insta360_preview,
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
        if self.sync.borrow().runner.progress().is_some() {
            self.cancel_subtitle_sync(true);
            return;
        }
        if !self.can_sync_subtitles() || self.controller.subtitle_preferences().can_undo_sync() {
            return;
        }
        let (Some(info), Some(player)) = (self.controller.media(), self.controller.player()) else {
            return;
        };
        let job = SyncJob {
            path: info.path,
            cache: self.speech.borrow().dirs().subtitles.join("sync"),
            ffmpeg: crate::cast::find_ffmpeg(),
        };
        let bridge = self.controller.bridge();
        let runner = self.sync.borrow().runner.clone();
        let started = runner.start(player, job, move |event| {
            bridge.push(Raw::SubtitleSync(Event::Sync(event)));
        });
        match started {
            Ok(_) => self.show_sync_progress(0),
            Err(StartError::MissingFfmpeg) => {
                self.osd_error(|| i18n::text(Key::SpeechErrorFfmpeg).to_owned());
            }
            Err(StartError::Busy) => {}
        }
    }

    /// Stops the alignment that runs, if any; `announce` says so.
    pub(crate) fn cancel_subtitle_sync(self: &Rc<Self>, announce: bool) {
        let cancelled = self.sync.borrow().runner.cancel();
        if cancelled {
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

    pub(crate) fn on_subtitle_sync_event(self: &Rc<Self>, event: Event) {
        let runner = self.sync.borrow().runner.clone();
        match event {
            Event::Sync(SyncEvent::Progress(id, percent)) if runner.is_current(id) => {
                self.show_sync_progress(percent);
            }
            Event::Sync(SyncEvent::Ready(id, ready)) if runner.is_current(id) => {
                self.speech_tell(crate::speech::Input::UserChoseSubtitle);
                let title = i18n::text(Key::SubtitleSyncTrack).to_string();
                // On the command queue, in order with the track picks and file loads asked for before.
                self.controller
                    .on_player("apply synchronized subtitles", move |p| {
                        ready.apply(p, title);
                    });
            }
            Event::Sync(SyncEvent::Finished(id, SyncOutcome::Failed(failure)))
                if !runner.was_cancelled(id) =>
            {
                self.sync_working();
                self.subtitle_sync_refused(failure);
            }
            // Also after a cancel at the last moment: the player has the track, so the menu offers Undo.
            // The cancel was answered already (or another file came), so nothing is said.
            Event::Sync(SyncEvent::Finished(id, SyncOutcome::Done(applied))) => {
                self.refresh_subtitle_sync_preferences();
                if runner.was_cancelled(id) {
                    return;
                }
                self.sync_working();
                let correction = applied.correction;
                let key = if correction.variable {
                    Key::SubtitleSyncVariable
                } else {
                    Key::SubtitleSyncShifted
                };
                let (shift, loses_styling) = (correction.shift_ms, applied.loses_styling);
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
            _ => {}
        }
    }

    fn refresh_subtitle_sync_preferences(&self) {
        self.controller.read_subtitle_preferences();
        if let Some(info) = self.controller.media() {
            self.controller.read_file_preferences(info.path);
        }
    }

    fn subtitle_sync_refused(self: &Rc<Self>, failure: SyncFailure) {
        let reason = match failure {
            SyncFailure::NoSpeech => Key::SubtitleSyncNoSpeech,
            SyncFailure::CueRange => Key::SubtitleSyncCueRange,
            SyncFailure::PoorMatch => Key::SubtitleSyncPoorMatch,
            SyncFailure::TracksChanged => Key::SubtitleSyncTracksChanged,
            SyncFailure::ReadFailed => Key::SubtitleSyncReadFailed,
        };
        self.osd_warning(move || {
            i18n::text_with(Key::SubtitleSyncRefused, &[("reason", i18n::text(reason))])
        });
    }
}
