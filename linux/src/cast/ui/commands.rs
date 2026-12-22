//! The playback commands while a TV plays: pause, seek, volume, mute and recasting.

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
            Command::TogglePause => self.cast_toggle_pause(),
            Command::SeekSecs(s) => self.cast_seek_relative(s),
            Command::SeekStep(d) => {
                self.cast_seek_relative(f64::from(d) * f64::from(settings.seek_step_secs))
            }
            Command::FrameOrMinute(d) => self.cast_seek_relative(f64::from(d) * 60.0),
            Command::VolumeStep(d) => {
                let current = self.cast.borrow().active.as_ref().map_or(0.0, |a| a.volume);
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
        let controller = self.cast_controller();
        match key {
            MediaKey::Play => controller.into_iter().for_each(|c| c.play()),
            MediaKey::Pause => controller.into_iter().for_each(|c| c.pause()),
            MediaKey::PlayPause => self.cast_toggle_pause(),
            MediaKey::Stop => self.stop_cast(),
            MediaKey::SeekBy(secs) => {
                let position = self
                    .cast
                    .borrow()
                    .active
                    .as_ref()
                    .map_or(0.0, |a| a.machine.position());
                self.cast_seek_to(position + secs);
            }
            MediaKey::SeekTo(secs) => self.cast_seek_to(secs),
            // Another file: handled as usual; when it loads the cast ends (`cast_file_loaded`).
            MediaKey::Next | MediaKey::Previous => return false,
        }
        true
    }

    fn cast_controller(&self) -> Option<Arc<lanterna_core::CastController>> {
        self.cast
            .borrow()
            .active
            .as_ref()
            .and_then(|a| cast::controller_of(&a.slot))
    }

    fn cast_toggle_pause(&self) {
        let Some(controller) = self.cast_controller() else {
            return;
        };
        match self
            .cast
            .borrow()
            .active
            .as_ref()
            .map(|a| a.machine.phase())
        {
            Some(Phase::Playing) => controller.pause(),
            Some(Phase::Paused) => controller.play(),
            _ => {}
        }
    }

    fn cast_seek_relative(self: &Rc<Self>, secs: f64) {
        let Some(position) = self
            .cast
            .borrow()
            .active
            .as_ref()
            .map(|a| a.machine.position())
        else {
            return;
        };
        self.cast_seek_to(position + secs);
        self.osd(move || i18n::seek_offset(secs), theme::OSD_HOLD);
    }

    /// Asks the TV to jump to `secs` (kept inside the file) and shows it at once.
    pub(crate) fn cast_seek_to(self: &Rc<Self>, secs: f64) {
        let Some(controller) = self.cast_controller() else {
            return;
        };
        {
            let mut c = self.cast.borrow_mut();
            let Some(active) = c.active.as_mut() else {
                return;
            };
            let end = active
                .machine
                .duration()
                .map_or(f64::MAX, |d| (d - 1.0).max(0.0));
            let target = secs.clamp(0.0, end);
            controller.seek(target);
            active.machine.set_position(target);
        }
        self.s.borrow_mut().scrub = None;
        self.sync_bar();
    }

    /// Volume of the TV, 0 to 100.
    pub(crate) fn cast_set_volume(self: &Rc<Self>, v: f64) {
        let v = v.round().clamp(0.0, 100.0);
        let controller = self.cast_controller();
        {
            let mut c = self.cast.borrow_mut();
            let Some(active) = c.active.as_mut() else {
                return;
            };
            active.volume = v;
            if v > 0.0 {
                active.muted_from = None;
            }
        }
        if let Some(c) = controller {
            c.set_volume(v as u8);
        }
        self.sync_bar();
        self.osd(move || i18n::volume(v), theme::OSD_HOLD);
    }

    fn cast_toggle_mute(self: &Rc<Self>) {
        let controller = self.cast_controller();
        let (muted, target) = {
            let mut c = self.cast.borrow_mut();
            let Some(active) = c.active.as_mut() else {
                return;
            };
            let muted = active.muted_from.is_none();
            let target = if muted {
                active.muted_from = Some(active.volume.max(10.0));
                0.0
            } else {
                active.muted_from.take().unwrap_or(20.0)
            };
            active.volume = target;
            (muted, target)
        };
        if let Some(c) = controller {
            c.set_volume(target as u8);
        }
        self.sync_bar();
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

    /// The audio or subtitle track changed: the TV plays the file again from where it is, with the new choice.
    pub(crate) fn cast_tracks_changed(self: &Rc<Self>) {
        if self.cast.borrow().active.as_ref().is_none_or(|a| a.leaving) {
            return;
        }
        // Restarting the timer on every change: the load happens once, with the latest choices.
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(RECAST_DEBOUNCE, move || {
            alive(&weak, |i| i.on_cast_recast_timer())
        });
        if let Some(old) = self.cast.borrow_mut().recast_timer.replace(id) {
            old.remove();
        }
    }

    fn on_cast_recast_timer(self: &Rc<Self>) {
        let (id, device, path, slot, cancel, recasts, start_at) = {
            let mut c = self.cast.borrow_mut();
            c.recast_timer = None;
            let Some(active) = c.active.as_mut().filter(|a| !a.leaving) else {
                return;
            };
            let start_at = active.machine.position();
            // While the controller is still connecting nothing is loaded yet: the start uses these choices.
            if cast::controller_of(&active.slot).is_some() {
                active.machine.reload(Instant::now());
            }
            (
                active.id,
                active.device.clone(),
                active.path.clone(),
                Arc::clone(&active.slot),
                Arc::clone(&active.cancel),
                Arc::clone(&active.recasts),
                start_at,
            )
        };
        let job = self.cast_job(id, &device, path, &slot, &cancel, start_at);
        log::info!("cast: tracks changed, casting again from {start_at:.1} s");
        recasts.request(job);
        self.sync_bar();
    }
}
