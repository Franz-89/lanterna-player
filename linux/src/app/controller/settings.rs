//! The user's settings as the controller applies them: delays, repeat, the output device.

use super::*;
use lanterna_core::HostSubtitles;

impl Controller {
    // ---- settings

    /// Applies new settings: the player re-applies what it can to the open file and the next ones,
    /// and the file on disk follows after a short quiet time. The volume the settings hold is the
    /// controller's own, so it is kept.
    pub fn update_settings(&self, mut new: Settings) {
        let old = {
            let mut current = self.settings.borrow_mut();
            new.volume = current.volume;
            new.window = current.window;
            std::mem::replace(&mut *current, new.clone())
        };
        let (device_changed, recent_changed) = (
            old.audio_device != new.audio_device,
            old.remember_recent != new.remember_recent,
        );
        let remember = new.remember_recent;
        let level_changed = old.level_horizon != new.level_horizon;
        let bridge = self.bridge.clone();
        self.run("update settings", None, move |p| {
            p.update_settings(new)?;
            // The 360 pass reads the levelling from the player: drawn again only once it has it.
            if level_changed {
                bridge.push(Raw::LevelApplied);
            }
            Ok(())
        });
        self.schedule_save();
        if device_changed {
            self.device_watch.borrow_mut().reset();
            self.check_audio_device();
        }
        if recent_changed {
            if remember {
                self.refresh_recent();
            } else {
                self.clear_recent();
            }
        }
        self.notify(&Update::Settings);
    }

    // ---- delays, repeat, output device

    /// The open file's remembered delays and tracks.
    pub fn file_preferences(&self) -> FilePrefs {
        self.file_prefs.borrow().1
    }

    /// The log conversion of the open file.
    pub fn log_colors(&self) -> lanterna_core::media::log_video::LogColors {
        self.log_colors.borrow().1.clone()
    }

    /// Reads the preferences the core holds for `path` on the worker thread.
    pub(crate) fn read_file_preferences(&self, path: String) {
        let bridge = self.bridge.clone();
        self.run("read file preferences", None, move |p| {
            bridge.push(Raw::LogColors {
                path: path.clone(),
                choice: p.log_colors(),
            });
            bridge.push(Raw::FilePrefs {
                path,
                prefs: p.file_preferences(),
            });
            Ok(())
        });
    }

    /// Moves the subtitle or audio delay of the open file by `step_ms` (`None` resets it) and
    /// remembers it; the new value comes back as [`Update::Delay`].
    pub fn change_delay(&self, audio: bool, step_ms: Option<i64>) {
        // The file the key was pressed for: if another one is loading by the time the command runs,
        // the delay is not applied to it.
        let Some(path) = self.media.borrow().as_ref().map(|m| m.path.clone()) else {
            return;
        };
        let bridge = self.bridge.clone();
        self.run("change delay", None, move |p| {
            if p.state().path.as_deref() != Some(path.as_str()) {
                return Ok(());
            }
            let prefs = p.file_preferences();
            let old = if audio {
                prefs.audio_delay
            } else {
                prefs.sub_delay
            }
            .unwrap_or_default();
            let ms = step_ms.map_or(0, |step| {
                crate::menus::delay_millis(old).saturating_add(step)
            });
            let seconds = ms as f64 / 1000.0;
            if audio {
                p.set_audio_delay(seconds)?;
            } else {
                p.set_subtitle_delay(seconds)?;
            }
            bridge.push(Raw::Delay { path, audio, ms });
            Ok(())
        });
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat.get()
    }

    /// Repeat off, the file, or the folder (the playlist wraps round after the last file).
    pub fn set_repeat(&self, mode: Repeat) {
        if self.repeat.replace(mode) == mode {
            return;
        }
        self.run("repeat", None, move |p| p.set_repeat(mode));
        self.notify(&Update::Repeat(mode));
    }

    /// Reads mpv properties on the player queue and calls `done` on the main loop with the values
    /// in the order of `names` (`None`: mpv could not tell yet). A read is a round trip to mpv's
    /// play loop and can wait while it is busy, so the main loop never makes one itself.
    pub fn read_properties(
        &self,
        names: &'static [&'static str],
        done: impl FnOnce(Vec<Option<String>>) + 'static,
    ) {
        if self.worker.borrow().is_none() {
            return done(vec![None; names.len()]);
        }
        let token = self.next_property_read.get();
        self.next_property_read.set(token + 1);
        self.property_reads
            .borrow_mut()
            .insert(token, Box::new(done));
        let bridge = self.bridge.clone();
        self.on_player("read properties", move |p| {
            let values = names.iter().map(|n| p.mpv_property(n).ok()).collect();
            bridge.push(Raw::Properties { token, values });
        });
    }

    /// Reads the subtitles the window draws itself ([`Player::set_subtitles_on_host`]) on the player
    /// queue and calls `done` on the main loop (with none when nothing plays).
    pub fn read_host_subtitles(&self, done: impl FnOnce(HostSubtitles) + 'static) {
        if self.worker.borrow().is_none() {
            return done(HostSubtitles::default());
        }
        let token = self.next_property_read.get();
        self.next_property_read.set(token + 1);
        self.property_reads
            .borrow_mut()
            .insert(token, Box::new(|values| done(host_subtitles_from(values))));
        let bridge = self.bridge.clone();
        self.on_player("read subtitles", move |p| {
            let text = p.host_subtitles().unwrap_or_default();
            let values = vec![
                Some(text.primary),
                Some(text.secondary),
                Some(text.secondary_position.to_string()),
            ];
            bridge.push(Raw::Properties { token, values });
        });
    }

    /// Answers every read still waiting with no values (the queue that held it is gone), so what
    /// waits for an answer is not stuck for good.
    pub(crate) fn end_property_reads(&self) {
        let waiting: Vec<_> = self.property_reads.borrow_mut().drain().collect();
        for (_, done) in waiting {
            done(Vec::new());
        }
    }

    /// The output devices mpv listed the last time they were read, as `(name, description)`.
    /// The list is read on the player queue ([`Controller::refresh_audio_devices`]): asking mpv
    /// for it can wait for its play loop, so the main thread never does.
    pub fn audio_devices(&self) -> Vec<(String, String)> {
        self.audio_devices.borrow().clone()
    }

    /// Reads the output devices off the main thread; the answer replaces the list of
    /// [`Controller::audio_devices`] and also settles the remembered device (see
    /// [`Controller::check_audio_device`]).
    pub fn refresh_audio_devices(&self) {
        if !self.persist {
            return;
        }
        let bridge = self.bridge.clone();
        self.run("read audio devices", None, move |p| {
            // A failed or empty list is a transient answer: it never counts as "missing".
            if let Ok(list) = p.audio_devices()
                && !list.is_empty()
            {
                bridge.push(Raw::AudioDevices(list));
            }
            Ok(())
        });
    }

    /// Checks, off the main thread and only when a device is remembered, that it is still there.
    pub fn check_audio_device(&self) {
        let remembered = self
            .settings
            .borrow()
            .audio_device
            .as_deref()
            .is_some_and(|name| name != "auto");
        if !remembered {
            self.device_watch.borrow_mut().reset();
            return;
        }
        self.refresh_audio_devices();
    }

    /// A non-empty device list arrived: it is kept for the menus, and the remembered device is
    /// looked for in it. The remembered device stays in the settings: while it is absent playback
    /// uses the default device, and the saved one is used again as soon as it is listed.
    pub(crate) fn on_audio_devices(&self, list: Vec<(String, String)>) {
        if self.closing.get() {
            return;
        }
        let names: Vec<String> = list.iter().map(|(name, _)| name.clone()).collect();
        *self.audio_devices.borrow_mut() = list;
        let remembered = self.settings.borrow().audio_device.clone();
        let step = self
            .device_watch
            .borrow_mut()
            .observe(remembered.as_deref(), &names);
        match step {
            Some(DeviceStep::UseAuto) => {
                self.run("audio device fallback", None, |p| {
                    p.mpv_command(&["set", "audio-device", "auto"])
                });
                self.notify(&Update::AudioDeviceMissing);
            }
            Some(DeviceStep::Restore(name)) => {
                self.run("audio device back", None, move |p| {
                    p.mpv_command(&["set", "audio-device", &name])
                });
            }
            None => {}
        }
    }
}

/// The answer of [`Controller::read_host_subtitles`] back from the values it travels as.
fn host_subtitles_from(values: Vec<Option<String>>) -> HostSubtitles {
    let mut values = values.into_iter().map(Option::unwrap_or_default);
    let mut next = || values.next().unwrap_or_default();
    HostSubtitles {
        primary: next(),
        secondary: next(),
        secondary_position: next().parse().unwrap_or_default(),
    }
}
