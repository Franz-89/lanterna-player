//! Playback menu preferences and deferred audio-device discovery.

use std::sync::Arc;

use lanterna_core::Repeat;

use super::App;
use crate::engine::CoreEvent;
use crate::menu::{AudioDevice, delay_millis};
use crate::strings::Key;

/// A pending first point or an active range, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) enum AbLoop {
    #[default]
    Off,
    Point(f64),
    Range(f64, f64),
}

impl AbLoop {
    pub(crate) fn menu_key(self) -> Key {
        match self {
            Self::Off => Key::MenuRepeatAb,
            Self::Point(_) => Key::MenuSetPointB,
            Self::Range(_, _) => Key::MenuClearAb,
        }
    }

    fn advance(self, position: f64) -> Self {
        if matches!(self, Self::Range(_, _)) {
            return Self::Off;
        }
        if !position.is_finite() || position < 0.0 {
            return self;
        }
        match self {
            Self::Off => Self::Point(position),
            Self::Point(a) if (position - a).abs() >= 0.001 => Self::Range(a.min(position), a.max(position)),
            _ => self,
        }
    }

    fn range(self) -> Option<(f64, f64)> {
        match self {
            Self::Range(a, b) => Some((a, b)),
            _ => None,
        }
    }
}

/// Audio-device bookkeeping. The list itself is read from the player's own mpv when needed.
#[derive(Default)]
pub(super) struct Devices {
    /// The remembered device is missing from a non-empty list and playback runs on the default one.
    fallback: bool,
}

impl App {
    pub(super) fn can_repeat_ab(&self) -> bool {
        self.has_media && !self.loading && !self.cast_active() && self.view_duration() > 0.0
    }

    /// Forgets the loop (and its marks on the bar) as soon as another file is about to start.
    pub(super) fn clear_ab_loop(&mut self) {
        if self.ab_loop != AbLoop::Off {
            self.ab_loop = AbLoop::Off;
            self.sync_bar();
        }
    }

    pub(super) fn cycle_ab_loop(&mut self) {
        if !self.can_repeat_ab() {
            return;
        }
        let Some(info) = &self.info else { return };
        let path = info.path.clone();
        let pos = self.seek_shown.map_or(self.st.position, |(target, _)| target).clamp(0.0, self.view_duration());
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
        self.osd(super::Osd::AbLoop(self.ab_loop));
    }

    pub(super) fn toggle_fill_screen(&mut self) {
        if self.win.audio || self.is_360() || self.loading {
            return;
        }
        self.fill_screen = !self.fill_screen;
        let enabled = self.fill_screen;
        self.engine.run("fill screen", move |p| p.set_fill_screen(enabled));
        self.osd(if enabled { Key::FillScreenOn } else { Key::FillScreenOff });
    }

    pub(super) fn rotate_video(&self, degrees: u32) {
        if self.win.audio || self.is_360() || self.loading {
            return;
        }
        let Some(info) = &self.info else { return };
        let path = info.path.clone();
        let events = Arc::clone(&self.events);
        self.engine.run("video rotation", move |p| {
            if p.state().path.as_deref() == Some(&path) && !p.projection().is_360()
                && p.file_preferences().rotation.unwrap_or_default() != degrees
            {
                p.set_rotation(degrees)?;
                let effective = (p.source_rotation()? + degrees) % 360;
                events.push(CoreEvent::Rotated { path, degrees, effective });
            }
            Ok(())
        });
    }

    pub(super) fn on_rotated(&mut self, path: String, degrees: u32, effective: u32) {
        let Some(info) = self.info.as_mut().filter(|info| info.path == path) else { return };
        info.video_rotation = effective;
        let size = super::video_dimensions(info);
        self.file_prefs.rotation = (degrees != 0).then_some(degrees);
        self.refit_current_video();
        self.with_ui(|ui| {
            ui.set_thumb_aspect(size.0, size.1);
            Ok(())
        });
        self.osd(super::Osd::Rotation(degrees));
    }

    pub(super) fn toggle_shuffle(&mut self) {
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
        self.osd(if enabled { Key::ShuffleOn } else { Key::ShuffleOff });
    }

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
            self.osd(super::Osd::warning(Key::AudioDeviceMissing));
        } else if present && self.devices.fallback {
            self.devices.fallback = false;
            self.engine.run("audio device back", move |p| p.mpv_command(&["set", "audio-device", &name]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ab_repeat_sets_points_then_clears() {
        let a = AbLoop::Off.advance(83.0);
        assert_eq!(a, AbLoop::Point(83.0));
        assert_eq!(a.range(), None);
        assert_eq!(a.menu_key(), Key::MenuSetPointB);
        let active = a.advance(130.0);
        assert_eq!(active.range(), Some((83.0, 130.0)));
        assert_eq!(active.menu_key(), Key::MenuClearAb);
        assert_eq!(active.advance(90.0), AbLoop::Off);
    }

    #[test]
    fn ab_repeat_accepts_reverse_points_and_ignores_empty_ranges() {
        let a = AbLoop::Point(9.0);
        assert_eq!(a.advance(4.0), AbLoop::Range(4.0, 9.0));
        assert_eq!(a.advance(9.0), a);
        assert_eq!(a.advance(f64::NAN), a);
        assert_eq!(AbLoop::Off.advance(-1.0), AbLoop::Off);
    }
}
