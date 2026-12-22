//! The playback commands while a TV plays: pause, seek, volume and mute.

use super::*;

impl Inner {
    // ------------------------------------------------------------------ commands

    /// Pause or play: the TV's while casting, the player's otherwise.
    pub(crate) fn toggle_pause_or_cast(self: &Rc<Self>) {
        if !self.cast_command(Command::TogglePause) {
            self.controller.toggle_pause();
        }
    }

    /// The transport commands of the window act on the TV while casting. True when handled here.
    pub(crate) fn cast_command(self: &Rc<Self>, cmd: Command) -> bool {
        if !self.cast_active() {
            return false;
        }
        let settings = self.controller.settings();
        match cmd {
            Command::TogglePause => {
                self.cast_input(Input::TogglePause);
            }
            Command::SeekSecs(s) => self.cast_seek_relative(s),
            Command::SeekStep(d) => {
                self.cast_seek_relative(f64::from(d) * f64::from(settings.seek_step_secs))
            }
            Command::FrameOrMinute(d) => self.cast_seek_relative(f64::from(d) * 60.0),
            Command::VolumeStep(d) => {
                let current = self.cast_view().map_or(0.0, |v| v.volume);
                self.cast_set_volume(lanterna_core::step_volume(
                    current,
                    d,
                    settings.volume_step,
                    lanterna_core::volume_limit(true),
                ));
            }
            Command::ToggleMute => self.cast_toggle_mute(),
            // Speed and chapters do not exist on the TV.
            Command::SpeedStep(_)
            | Command::SpeedReset
            | Command::NextChapter
            | Command::PreviousChapter => {}
            _ => return false,
        }
        true
    }

    /// Media keys (MPRIS) while casting. True when handled here.
    pub(crate) fn cast_media_key(self: &Rc<Self>, key: MediaKey) -> bool {
        if !self.cast_active() {
            return false;
        }
        let input = match key {
            MediaKey::Play => Input::Play,
            MediaKey::Pause => Input::Pause,
            MediaKey::PlayPause => Input::TogglePause,
            MediaKey::Stop => Input::Stop,
            MediaKey::SeekBy(secs) => Input::SeekBy(secs),
            MediaKey::SeekTo(secs) => Input::SeekTo(secs),
            // Another file: handled as usual; when it loads the cast ends (`cast_file_loaded`).
            MediaKey::Next | MediaKey::Previous => return false,
        };
        self.cast_input(input);
        true
    }

    fn cast_seek_relative(self: &Rc<Self>, secs: f64) {
        if self.commands_work() {
            self.cast_input(Input::SeekBy(secs));
            self.osd(move || i18n::seek_offset(secs), theme::OSD_HOLD);
        }
    }

    /// Asks the TV to jump to `secs` and shows it at once.
    pub(crate) fn cast_seek_to(self: &Rc<Self>, secs: f64) {
        self.s.borrow_mut().scrub = None;
        self.cast_input(Input::SeekTo(secs));
        self.sync_bar();
    }

    /// Volume of the TV, 0 to 100.
    pub(crate) fn cast_set_volume(self: &Rc<Self>, v: f64) {
        self.cast_input(Input::SetVolume(v));
        // Also when nothing changed: a slider that was moved goes back.
        self.sync_bar();
        if self.commands_work()
            && let Some(view) = self.cast_view()
        {
            self.osd(move || i18n::volume(view.volume), theme::OSD_HOLD);
        }
    }

    fn cast_toggle_mute(self: &Rc<Self>) {
        if !self.commands_work() {
            return;
        }
        self.cast_input(Input::ToggleMute);
        let muted = self.cast_view().is_some_and(|v| v.muted);
        self.osd(
            move || {
                if muted {
                    i18n::muted().to_owned()
                } else {
                    i18n::unmuted().to_owned()
                }
            },
            theme::OSD_HOLD,
        );
    }
}
