//! Playback menu preferences and deferred audio-device discovery.

use std::sync::Arc;

use lanterna_core::Repeat;

use crate::app::App;
use crate::menus::menu::{AudioDevice, delay_millis};
use crate::strings::Key;
use crate::video::engine::CoreEvent;

pub(crate) use lanterna_core::library::playlist::AbLoop;

/// The label of the A-B menu entry: what the next press does.
pub(crate) fn ab_menu_key(ab: AbLoop) -> Key {
    match ab {
        AbLoop::Off => Key::MenuRepeatAb,
        AbLoop::Point(_) => Key::MenuSetPointB,
        AbLoop::Range(_, _) => Key::MenuClearAb,
    }
}

/// Audio-device bookkeeping. The list is read from the player's own mpv on the engine thread (it asks the
/// audio driver, which can be slow) and kept here for the menu.
#[derive(Default)]
pub(crate) struct Devices {
    /// The devices of the last refresh.
    list: Vec<AudioDevice>,
    /// The remembered device is missing from a non-empty list and playback runs on the default one.
    fallback: bool,
}

impl App {
    pub(crate) fn can_repeat_ab(&self) -> bool {
        self.has_media
            && self.profile.ab_loop
            && !self.loading
            && !self.cast_active()
            && self.view_duration() > 0.0
    }

    /// Forgets the loop (and its marks on the bar) as soon as another file is about to start.
    pub(crate) fn clear_ab_loop(&mut self) {
        if self.ab_loop != AbLoop::Off {
            self.ab_loop = AbLoop::Off;
            self.sync_bar();
        }
    }

    pub(crate) fn cycle_ab_loop(&mut self) {
        if !self.can_repeat_ab() {
            return;
        }
        let Some(info) = &self.info else { return };
        let path = info.path.clone();
        let pos = self
            .seek_shown
            .map_or_else(|| self.position_now(), |(target, _)| target)
            .clamp(0.0, self.view_duration());
        let old = self.ab_loop;
        self.ab_loop = old.advance(pos);
        let range = self.ab_loop.range();
        if range != old.range() {
            let events = Arc::clone(&self.events);
            self.engine.run("A-B repeat", move |p| {
                if !p.set_ab_loop(&path, range)? && range.is_some() {
                    events.push(CoreEvent::AbLoopRefused { path });
                }
                Ok(())
            });
        }
        self.sync_bar();
        self.osd(crate::controls::osd::Osd::AbLoop(self.ab_loop));
    }

    pub(crate) fn toggle_fill_screen(&mut self) {
        if !self.profile.fill_screen || self.is_360() || self.loading {
            return;
        }
        self.fill_screen = !self.fill_screen;
        let enabled = self.fill_screen;
        self.engine
            .run("fill screen", move |p| p.set_fill_screen(enabled));
        self.osd(if enabled {
            Key::FillScreenOn
        } else {
            Key::FillScreenOff
        });
    }

    pub(crate) fn rotate_video(&mut self, degrees: u32) {
        if !self.profile.rotate || self.is_360() || self.loading {
            return;
        }
        if self.file_prefs.rotation.unwrap_or_default() == degrees {
            return;
        }
        let Some(info) = &self.info else { return };
        self.file_prefs.rotation = (degrees != 0).then_some(degrees);
        let path = info.path.clone();
        let events = Arc::clone(&self.events);
        self.engine.run("video rotation", move |p| {
            if p.state().path.as_deref() == Some(&path) && !p.projection().is_360() {
                p.set_rotation(degrees)?;
                let effective = (p.source_rotation()? + degrees) % 360;
                events.push(CoreEvent::Rotated {
                    path,
                    degrees,
                    effective,
                });
            }
            Ok(())
        });
    }

    pub(crate) fn on_rotated(&mut self, path: String, degrees: u32, effective: u32) {
        let Some(info) = self.info.as_mut().filter(|info| info.path == path) else {
            return;
        };
        info.video_rotation = effective;
        let size = crate::app::video_dimensions(info);
        self.file_prefs.rotation = (degrees != 0).then_some(degrees);
        if !self.profile.image_pipeline {
            self.refit_current_video();
        }
        self.with_ui(|ui| {
            ui.set_thumb_aspect(size.0, size.1);
            Ok(())
        });
        self.sync_bar();
        self.osd(crate::controls::osd::Osd::Rotation(degrees));
    }

    /// Convert the log recording to Rec.709 with `choice` (or switch the conversion off) for the file
    /// that is open now.
    pub(crate) fn set_log_colors(&self, choice: lanterna_core::media::log_video::LogColors) {
        if let Some(info) = &self.info {
            self.set_log_colors_for(info.loaded_at, choice);
        }
    }

    /// The same for the load that reported `loaded_at`: a choice that outlived its file (a dialog that
    /// returned after the next episode began) is dropped by the core.
    pub(crate) fn set_log_colors_for(
        &self,
        loaded_at: std::time::Instant,
        choice: lanterna_core::media::log_video::LogColors,
    ) {
        if !self.has_media || self.loading || !self.profile.log_colors {
            return;
        }
        let Some(info) = &self.info else { return };
        let path = info.path.clone();
        let events = Arc::clone(&self.events);
        self.engine.run("log colors", move |p| {
            let file = choice
                .lut_path()
                .and_then(|lut| lut.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            match p.set_log_colors_for_load(loaded_at, choice) {
                Ok(()) => events.push(CoreEvent::LogColors {
                    path,
                    choice: p.log_colors(),
                }),
                Err(error) => events.push(CoreEvent::LogColorsFailed {
                    file,
                    reason: lanterna_core::media::log_video::reason_of(&error),
                }),
            }
            Ok(())
        });
    }

    pub(crate) fn toggle_shuffle(&mut self) {
        if !self.has_media || self.loading || self.folder.is_none_or(|(_, count)| count < 2) {
            return;
        }
        // The check mark follows the core's state, read back when the playlist changes.
        let enabled = !self.shuffled;
        let events = Arc::clone(&self.events);
        self.engine.run("shuffle", move |p| {
            p.set_shuffle(enabled)?;
            events.push(CoreEvent::PlaylistChanged { merged: false });
            Ok(())
        });
        self.osd(if enabled {
            Key::ShuffleOn
        } else {
            Key::ShuffleOff
        });
    }

    pub(crate) fn read_file_preferences(&self, path: String) {
        let events = Arc::clone(&self.events);
        self.engine.run("read file preferences", move |p| {
            events.push(CoreEvent::LogColors {
                path: path.clone(),
                choice: p.log_colors(),
            });
            events.push(CoreEvent::FilePreferences {
                path,
                prefs: p.file_preferences(),
            });
            Ok(())
        });
    }

    pub(crate) fn change_delay(&self, audio: bool, step: Option<i64>) {
        let Some(info) = &self.info else { return };
        if !self.has_media
            || self.loading
            || (audio && self.st.audio_track.is_none())
            || (!audio && !self.profile.subtitles)
        {
            return;
        }
        let path = info.path.clone();
        let events = Arc::clone(&self.events);
        self.engine.run("change track delay", move |p| {
            if p.state().path.as_deref() != Some(&path) {
                return Ok(());
            }
            let prefs = p.file_preferences();
            let old = if audio {
                prefs.audio_delay
            } else {
                prefs.sub_delay
            }
            .unwrap_or_default();
            let ms = step.map_or(0, |step| delay_millis(old).saturating_add(step));
            let seconds = ms as f64 / 1000.0;
            if audio {
                p.set_audio_delay(seconds)?;
            } else {
                p.set_subtitle_delay(seconds)?;
            }
            events.push(CoreEvent::DelayChanged { path, audio, ms });
            Ok(())
        });
    }

    pub(crate) fn cycle_repeat(&mut self) {
        self.set_repeat(self.repeat.next());
    }

    pub(crate) fn set_repeat(&mut self, mode: Repeat) {
        if self.repeat == mode {
            return;
        }
        self.repeat = mode;
        self.engine.run("repeat", move |p| {
            p.mpv_command(&[
                "set",
                "loop-file",
                if mode == Repeat::File { "inf" } else { "no" },
            ])?;
            p.set_repeat(mode)
        });
        self.series_ensure_timer();
        self.sync_bar();
        self.sync_integrations();
        self.osd(crate::controls::osd::Osd::Repeat(mode));
    }

    pub(crate) fn toggle_clearer_dialogue(&mut self) {
        self.settings.clearer_dialogue = !self.settings.clearer_dialogue;
        self.commit_settings(true);
        self.clearer_dialogue_notice();
    }

    pub(super) fn clearer_dialogue_notice(&mut self) {
        self.osd(if self.settings.clearer_dialogue {
            Key::ClearerDialogueOn
        } else {
            Key::ClearerDialogueOff
        });
    }

    /// The devices of the last refresh (see `check_remembered_device`); empty before the first one.
    pub(crate) fn audio_devices(&self) -> Vec<AudioDevice> {
        self.devices.list.clone()
    }

    /// Stores the list the engine thread read.
    pub(crate) fn on_audio_devices(&mut self, list: Vec<(String, String)>) {
        self.devices.list = list
            .into_iter()
            .map(|(name, description)| AudioDevice { name, description })
            .collect();
    }

    /// Refreshes the device list off the UI thread and, when a device is remembered, checks that it is
    /// still there.
    pub(crate) fn check_remembered_device(&mut self) {
        let name = self
            .settings
            .audio_device
            .clone()
            .filter(|name| name != "auto");
        if name.is_none() {
            self.devices.fallback = false;
        }
        if self.opts.measure || self.shutting_down {
            return;
        }
        let events = Arc::clone(&self.events);
        self.engine.run("check audio device", move |p| {
            // A failed or empty list is a transient answer: it never counts as "missing".
            if let Ok(list) = p.audio_devices()
                && !list.is_empty()
            {
                if let Some(name) = name {
                    let present = list.iter().any(|(n, _)| *n == name);
                    events.push(CoreEvent::AudioDevice { name, present });
                }
                events.push(CoreEvent::AudioDevices(list));
            }
            Ok(())
        });
    }

    pub(crate) fn set_audio_device(&mut self, name: Option<String>) {
        if self.settings.audio_device != name {
            self.settings.audio_device = name;
            self.devices.fallback = false;
            self.commit_settings(true);
        }
    }

    /// The remembered device is kept in the settings: while it is absent playback uses the default
    /// device, and the saved one is used again as soon as it is listed.
    pub(crate) fn on_audio_device(&mut self, name: String, present: bool) {
        if self.shutting_down || self.settings.audio_device.as_deref() != Some(name.as_str()) {
            return;
        }
        if !present && !self.devices.fallback {
            self.devices.fallback = true;
            self.engine.run("audio device fallback", |p| {
                p.mpv_command(&["set", "audio-device", "auto"])
            });
            self.osd(crate::controls::osd::Osd::warning(Key::AudioDeviceMissing));
        } else if present && self.devices.fallback {
            self.devices.fallback = false;
            self.engine.run("audio device back", move |p| {
                p.mpv_command(&["set", "audio-device", &name])
            });
        }
    }
}

#[cfg(test)]
mod tests;
