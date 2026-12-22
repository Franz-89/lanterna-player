//! Starting a cast: the job and the first events.

use super::*;

impl Inner {
    // ------------------------------------------------------------------ starting

    pub(crate) fn cast_job(
        &self,
        id: u64,
        device: &cast::CastDevice,
        path: PathBuf,
        slot: &cast::ControllerSlot,
        cancel: &Arc<AtomicBool>,
        start_at: f64,
    ) -> CastJob {
        let st = self.controller.state();
        let title = match self.controller.media() {
            Some(info) if self.is_audio() => {
                i18n::audio_window_title(&window::media_title(&info), info.artist.as_deref())
            }
            Some(info) => window::media_title(&info),
            None => lanterna_core::media::address::display_name(&path),
        };
        CastJob {
            id,
            device: device.clone(),
            ffmpeg: cast::find_ffmpeg(),
            encoders: Arc::clone(&self.cast.borrow().encoders),
            burn_filter: Arc::clone(&self.cast.borrow().burn_filter),
            player: self.controller.player(),
            path,
            title,
            start_at,
            prefs: CastPrefs {
                quality: self.controller.settings().cast_quality,
                audio_track: st.audio_track,
                sub_track: st.subtitle_track,
                keep_sub_style: self.cast.borrow().keep_sub_style,
            },
            events: Arc::clone(&self.cast_events),
            slot: Arc::clone(slot),
            cancel: Arc::clone(cancel),
            lan: Arc::clone(&self.remote.borrow().lan),
        }
    }

    pub(crate) fn start_cast(self: &Rc<Self>, device_id: u64) {
        if self.cast_active()
            || !self.s.borrow().wanted
            || self.cast.borrow().closed
            || self.playing_address()
        {
            return;
        }
        self.cancel_subtitle_sync(false);
        self.intro_closed();
        self.end_countdown_cancelled("a cast started");
        let Some(device) = self
            .cast
            .borrow()
            .devices
            .iter()
            .find(|k| k.id == device_id)
            .map(|k| k.device.clone())
        else {
            return;
        };
        let Some(info) = self.controller.media() else {
            return;
        };
        let path = PathBuf::from(&info.path);
        let st = self.controller.state();
        // A sleep-timer fade in progress is not the user's volume: send and keep the real one.
        let volume = self.series.borrow().fade.base().unwrap_or(st.volume);
        self.restore_volume();
        // A file that has just ended starts from the beginning on the TV (same rule on every platform).
        let start_at = lanterna_core::cast::jobs::start_position(st.position, st.duration);
        let id = {
            let mut c = self.cast.borrow_mut();
            let id = c.next_session;
            c.next_session += 1;
            id
        };
        let sleep = SleepGuard::new(
            self.window.application(),
            Some(self.window.upcast_ref::<gtk::Window>()),
        );
        let active = Active::new(
            id,
            device.clone(),
            path.clone(),
            Machine::new(start_at, st.duration),
            volume.clamp(0.0, 100.0),
            st.paused,
            sleep,
        );
        let (slot, cancel, recasts) = (
            Arc::clone(&active.slot),
            Arc::clone(&active.cancel),
            Arc::clone(&active.recasts),
        );
        let job = self.cast_job(id, &device, path, &slot, &cancel, start_at);
        log::info!(
            "cast: starting on {} ({}) at {:.1} s",
            device.name,
            device.ip,
            start_at
        );
        // Casting and the speech work compete for the same disk, ffmpeg and graphics card: whatever
        // generates or translates subtitles stops (with its servers) and does not come back by itself.
        self.speech_cancel(false);
        self.translate_cancel(false);
        self.cast.borrow_mut().active = Some(active);
        // The picture stays where it is while the TV plays; the file is not unloaded.
        self.controller.set_paused(true);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(TICK, move || match weak.upgrade() {
            Some(i) => i.on_cast_tick(id),
            None => glib::ControlFlow::Break,
        });
        cast::spawn_start(job, recasts);
        self.show_controls();
        self.sync_bar();
        self.refresh_cast_menus();
    }
}
