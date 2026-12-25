//! Windows subtitle menu actions and the background alignment worker.

use std::sync::Arc;
use std::time::Instant;

use lanterna_core::library::resume::SubtitlePrefs;
use lanterna_core::media::tracks::sync::{
    StartError, SyncEvent, SyncFacts, SyncFailure, SyncJob, SyncOutcome, SyncRunner,
    can_sync_subtitles,
};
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
    runner: SyncRunner,
}

#[derive(Debug, Clone)]
pub(crate) enum Event {
    Preferences { load: Instant, prefs: SubtitlePrefs },
    Sync(SyncEvent),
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
            progress: self.subtitle_sync.runner.progress(),
            undo: self.subtitle_sync.prefs.can_undo_sync(),
        }
    }

    pub(crate) fn subtitle_sync_status(&self) -> Option<String> {
        self.subtitle_sync.runner.progress().map(sync_progress)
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
                can_sync_subtitles(&SyncFacts {
                    path: &info.path,
                    tracks: &info.tracks,
                    audio_track: self.st.audio_track,
                    subtitle_track: self.st.subtitle_track,
                    insta360_preview: info.insta360_preview,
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
        if self.subtitle_sync.runner.progress().is_some() {
            self.cancel_subtitle_sync(true);
            return;
        }
        if !self.can_sync_subtitles() || self.subtitle_sync.prefs.can_undo_sync() {
            return;
        }
        let (Some(info), Some(player)) = (self.info.as_ref(), self.engine.player()) else {
            return;
        };
        let job = SyncJob {
            path: info.path.clone(),
            cache: self.speech.dirs().subtitles.join("sync"),
            ffmpeg: crate::speech::procs::bundled_ffmpeg(),
        };
        let events = Arc::clone(&self.events);
        let started = self.subtitle_sync.runner.start(player, job, move |event| {
            notify(&events, Event::Sync(event))
        });
        match started {
            Ok(_) => self.show_sync_progress(0),
            Err(StartError::MissingFfmpeg) => self.osd(Osd::error(Key::SpeechErrorFfmpeg)),
            Err(StartError::Busy) => {}
        }
    }

    pub(crate) fn cancel_subtitle_sync(&mut self, announce: bool) {
        if self.subtitle_sync.runner.cancel() && announce {
            self.osd(Key::SubtitleSyncCancelled);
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

    pub(crate) fn on_subtitle_sync_event(&mut self, event: Event) {
        match event {
            Event::Preferences { load, prefs } if Some(load) == self.subtitle_load() => {
                self.subtitle_sync.prefs = prefs;
            }
            Event::Sync(SyncEvent::Progress(id, percent))
                if self.subtitle_sync.runner.is_current(id) =>
            {
                self.show_sync_progress(percent);
            }
            Event::Sync(SyncEvent::Ready(id, ready))
                if self.subtitle_sync.runner.is_current(id) =>
            {
                self.speech_tell(crate::speech::Input::UserChoseSubtitle);
                let title = strings::text(Key::SubtitleSyncTrack).to_string();
                // On the command queue, in order with the track picks and file loads asked for before.
                self.engine.run("apply synchronized subtitles", move |p| {
                    ready.apply(p, title);
                    Ok(())
                });
            }
            Event::Sync(SyncEvent::Finished(id, SyncOutcome::Failed(failure)))
                if !self.subtitle_sync.runner.was_cancelled(id) =>
            {
                self.subtitle_sync_refused(failure);
            }
            // Also after a cancel at the last moment: the player has the track, so the menu offers Undo.
            // The cancel was answered already (or another file came), so nothing is said.
            Event::Sync(SyncEvent::Finished(id, SyncOutcome::Done(applied))) => {
                self.refresh_subtitle_sync_preferences();
                if self.subtitle_sync.runner.was_cancelled(id) {
                    return;
                }
                let correction = applied.correction;
                let key = if correction.variable {
                    Key::SubtitleSyncVariable
                } else {
                    Key::SubtitleSyncShifted
                };
                let mut message =
                    strings::text_with(key, &[("value", &strings::delay_ms(correction.shift_ms))]);
                if applied.loses_styling {
                    message.push('\n');
                    message.push_str(strings::text(Key::SubtitleSyncStyleLost));
                }
                self.osd(Osd::Message(message));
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

    fn subtitle_sync_refused(&mut self, failure: SyncFailure) {
        let reason = match failure {
            SyncFailure::NoSpeech => Key::SubtitleSyncNoSpeech,
            SyncFailure::CueRange => Key::SubtitleSyncCueRange,
            SyncFailure::PoorMatch => Key::SubtitleSyncPoorMatch,
            SyncFailure::TracksChanged => Key::SubtitleSyncTracksChanged,
            SyncFailure::ReadFailed => Key::SubtitleSyncReadFailed,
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
