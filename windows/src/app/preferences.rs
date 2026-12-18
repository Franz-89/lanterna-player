//! Playback menu preferences and deferred audio-device discovery.

use std::sync::Arc;

use lanterna_core::Repeat;

use super::App;
use crate::engine::CoreEvent;
use crate::menu::{AudioDevice, delay_millis};
use crate::strings::Key;

/// Audio-device bookkeeping. The list itself is read from the player's own mpv when needed.
#[derive(Default)]
pub(super) struct Devices {
    /// The remembered device is missing from a non-empty list and playback runs on the default one.
    fallback: bool,
}

impl App {
    pub(super) fn read_file_preferences(&self, path: String) {
        let events = Arc::clone(&self.events);
        self.engine.run("read file preferences", move |p| {
            events.push(CoreEvent::FilePreferences { path, prefs: p.file_preferences() });
            Ok(())
        });
    }

    pub(super) fn change_delay(&self, audio: bool, step: Option<i64>) {
        let Some(info) = &self.info else { return };
        if !self.has_media || self.loading || (audio && self.st.audio_track.is_none()) || (!audio && self.win.audio) {
            return;
        }
        let path = info.path.clone();
        let events = Arc::clone(&self.events);
        self.engine.run("change track delay", move |p| {
            if p.state().path.as_deref() != Some(&path) {
                return Ok(());
            }
            let prefs = p.file_preferences();
            let old = if audio { prefs.audio_delay } else { prefs.sub_delay }.unwrap_or_default();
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

    pub(super) fn cycle_repeat(&mut self) {
        self.set_repeat(match self.repeat {
            Repeat::Off => Repeat::File,
            Repeat::File => Repeat::Folder,
            Repeat::Folder => Repeat::Off,
        });
    }

    pub(super) fn set_repeat(&mut self, mode: Repeat) {
        if self.repeat == mode {
            return;
        }
        self.repeat = mode;
        self.engine.run("repeat", move |p| {
            p.mpv_command(&["set", "loop-file", if mode == Repeat::File { "inf" } else { "no" }])?;
            p.set_repeat(mode)
        });
        self.sync_bar();
        self.sync_integrations();
        self.osd(super::Osd::Repeat(mode));
    }

    pub(super) fn toggle_clearer_dialogue(&mut self) {
        self.settings.clearer_dialogue = !self.settings.clearer_dialogue;
        self.commit_settings(true);
        self.clearer_dialogue_notice();
    }

    pub(super) fn clearer_dialogue_notice(&mut self) {
        self.osd(if self.settings.clearer_dialogue { Key::ClearerDialogueOn } else { Key::ClearerDialogueOff });
    }

    /// The devices mpv lists now. An empty or failed read gives an empty list.
    pub(super) fn audio_devices(&self) -> Vec<AudioDevice> {
        let Some(player) = self.engine.player() else { return Vec::new() };
        player.audio_devices().unwrap_or_default().into_iter()
            .map(|(name, description)| AudioDevice { name, description }).collect()
    }

    /// Checks, off the UI thread and only when a device is remembered, that it is still there.
    pub(super) fn check_remembered_device(&mut self) {
        let Some(name) = self.settings.audio_device.clone().filter(|name| name != "auto") else {
            self.devices.fallback = false;
            return;
        };
        if self.opts.measure || self.shutting_down {
            return;
        }
        let events = Arc::clone(&self.events);
        self.engine.run("check audio device", move |p| {
            // A failed or empty list is a transient answer: it never counts as "missing".
            if let Ok(list) = p.audio_devices() && !list.is_empty() {
                let present = list.iter().any(|(n, _)| *n == name);
                events.push(CoreEvent::AudioDevice { name, present });
            }
            Ok(())
        });
    }

    pub(super) fn set_audio_device(&mut self, name: Option<String>) {
        if self.settings.audio_device != name {
            self.settings.audio_device = name;
            self.devices.fallback = false;
            self.commit_settings(true);
        }
    }

    /// The remembered device is kept in the settings: while it is absent playback uses the default
    /// device, and the saved one is used again as soon as it is listed.
    pub(super) fn on_audio_device(&mut self, name: String, present: bool) {
        if self.shutting_down || self.settings.audio_device.as_deref() != Some(name.as_str()) {
            return;
        }
        if !present && !self.devices.fallback {
            self.devices.fallback = true;
            self.engine.run("audio device fallback", |p| p.mpv_command(&["set", "audio-device", "auto"]));
            self.osd(Key::AudioDeviceMissing);
        } else if present && self.devices.fallback {
            self.devices.fallback = false;
            self.engine.run("audio device back", move |p| p.mpv_command(&["set", "audio-device", &name]));
        }
    }
}
