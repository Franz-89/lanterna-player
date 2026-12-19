//! Commands: what the transport of the window does to the TV while casting.

use super::*;

impl Shared {
    /// Starts casting `request.path` to the TV `request.device_id`. False when a cast is already
    /// running or the TV is not in the list.
    pub(super) fn start(self: &Arc<Self>, player: Arc<lc::Player>, request: CastRequest) -> bool {
        let (job, recasts, id) = {
            let mut state = self.lock();
            if state.active.is_some() {
                return false;
            }
            let Some(device) = state
                .devices
                .iter()
                .find(|k| k.id == request.device_id)
                .map(|k| k.device.clone())
            else {
                return false;
            };
            let id = state.next_session;
            state.next_session += 1;
            let path = PathBuf::from(&request.path);
            // A file that has just ended starts from the beginning on the TV (same rule on every platform).
            let start_at =
                lanterna_core::cast::jobs::start_position(request.position, request.duration);
            let slot: ControllerSlot = Arc::new(Mutex::new(None));
            let cancel = Arc::new(AtomicBool::new(false));
            let recasts = Recasts::new();
            let prefs = CastPrefs {
                quality: request.quality.into(),
                audio_track: request.audio_track,
                sub_track: request.sub_track,
                keep_sub_style: request.keep_sub_style,
            };
            log::info!(
                "cast: starting on {} ({}) at {:.1} s",
                device.name,
                device.ip,
                start_at
            );
            let job = CastJob {
                id,
                device: device.clone(),
                ffmpeg: self.ffmpeg.clone(),
                encoders: Arc::clone(&self.encoders),
                player: Arc::clone(&player),
                path: path.clone(),
                title: request.title.clone(),
                start_at,
                prefs,
                shared: Arc::clone(self),
                slot: Arc::clone(&slot),
                cancel: Arc::clone(&cancel),
            };
            state.quality = request.quality;
            state.active = Some(Active {
                id,
                device,
                path,
                title: request.title,
                player,
                slot,
                cancel,
                machine: Machine::new(start_at, request.duration),
                volume: request.volume.clamp(0.0, 100.0),
                muted_from: None,
                leaving: false,
                started_once: false,
                was_paused: request.paused,
                recasts: Arc::clone(&recasts),
            });
            (job, recasts, id)
        };
        spawn_start(job, recasts);
        let me = Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("lanterna-cast-tick".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_secs(1));
                    if !me.tick(id) {
                        break;
                    }
                }
            });
        self.observer.on_snapshot(self.snapshot());
        true
    }

    /// The audio or subtitle track changed: the TV plays the file again from where it is, with the
    /// new choice.
    pub(super) fn recast(
        self: &Arc<Self>,
        audio_track: Option<i64>,
        sub_track: Option<i64>,
        keep_sub_style: bool,
    ) {
        let (job, recasts) = {
            let mut state = self.lock();
            let quality = state.quality;
            let Some(active) = state.active.as_mut().filter(|a| !a.leaving) else {
                return;
            };
            let start_at = active.machine.position();
            // While the controller is still connecting nothing is loaded yet: the start uses these choices.
            if controller_of(&active.slot).is_some() {
                active.machine.reload(Instant::now());
            }
            log::info!("cast: tracks changed, casting again from {start_at:.1} s");
            let job = CastJob {
                id: active.id,
                device: active.device.clone(),
                ffmpeg: self.ffmpeg.clone(),
                encoders: Arc::clone(&self.encoders),
                player: Arc::clone(&active.player),
                path: active.path.clone(),
                title: active.title.clone(),
                start_at,
                prefs: CastPrefs {
                    quality: quality.into(),
                    audio_track,
                    sub_track,
                    keep_sub_style,
                },
                shared: Arc::clone(self),
                slot: Arc::clone(&active.slot),
                cancel: Arc::clone(&active.cancel),
            };
            (job, Arc::clone(&active.recasts))
        };
        recasts.request(job);
        self.observer.on_snapshot(self.snapshot());
    }

    /// The user asks to stop: the TV is stopped on a worker and the window resumes from where the TV was.
    pub(super) fn stop(self: &Arc<Self>) {
        let (id, controller) = {
            let mut state = self.lock();
            let Some(active) = state.active.as_mut() else {
                return;
            };
            if active.leaving {
                return;
            }
            active.leaving = true;
            active.cancel.store(true, Ordering::SeqCst);
            (active.id, take_controller(&active.slot))
        };
        log::info!("cast: stopping on request");
        self.stop_in_background(controller, id, true);
        self.observer.on_snapshot(self.snapshot());
    }

    pub(super) fn controller(&self) -> Option<Arc<CastController>> {
        self.lock()
            .active
            .as_ref()
            .and_then(|a| controller_of(&a.slot))
    }

    pub(super) fn play(&self) {
        if let Some(c) = self.controller() {
            c.play();
        }
    }

    pub(super) fn pause(&self) {
        if let Some(c) = self.controller() {
            c.pause();
        }
    }

    pub(super) fn toggle_pause(&self) {
        let phase = self
            .lock()
            .active
            .as_ref()
            .map(|a| CastPhase::from(a.machine.phase()));
        match phase {
            Some(CastPhase::Playing) => self.pause(),
            Some(CastPhase::Paused) => self.play(),
            _ => {}
        }
    }

    /// Asks the TV to jump to `secs` (kept inside the file) and shows it at once.
    pub(super) fn seek(self: &Arc<Self>, secs: f64) {
        let target = {
            let mut state = self.lock();
            let Some(active) = state.active.as_mut().filter(|a| !a.leaving) else {
                return;
            };
            let Some(controller) = controller_of(&active.slot) else {
                return;
            };
            let end = active
                .machine
                .duration()
                .map_or(f64::MAX, |d| (d - 1.0).max(0.0));
            let target = secs.clamp(0.0, end);
            controller.seek(target);
            active.machine.set_position(target);
            target
        };
        log::debug!("cast: seek to {target:.1} s");
        self.observer.on_snapshot(self.snapshot());
    }

    /// Volume of the TV, 0 to 100.
    pub(super) fn set_volume(self: &Arc<Self>, volume: f64) {
        {
            let mut state = self.lock();
            let Some(active) = state.active.as_mut().filter(|a| !a.leaving) else {
                return;
            };
            let v = volume.round().clamp(0.0, 100.0);
            active.volume = v;
            if v > 0.0 {
                active.muted_from = None;
            }
            if let Some(c) = controller_of(&active.slot) {
                c.set_volume(v as u8);
            }
        }
        self.observer.on_snapshot(self.snapshot());
    }

    pub(super) fn toggle_mute(self: &Arc<Self>) {
        {
            let mut state = self.lock();
            let Some(active) = state.active.as_mut().filter(|a| !a.leaving) else {
                return;
            };
            let target = if active.muted_from.is_none() {
                active.muted_from = Some(active.volume.max(10.0));
                0.0
            } else {
                active.muted_from.take().unwrap_or(20.0)
            };
            active.volume = target;
            if let Some(c) = controller_of(&active.slot) {
                c.set_volume(target as u8);
            }
        }
        self.observer.on_snapshot(self.snapshot());
    }

    /// Another file is being opened: the TV stops and the window goes back to its local state.
    pub(super) fn leave(self: &Arc<Self>) {
        let left = {
            let mut state = self.lock();
            self.end_cast(&mut state, CastResume::Restore, 0.0, None, true)
        };
        if left.is_some() {
            self.publish(Outcome {
                changed: true,
                left,
                ..Outcome::default()
            });
        }
    }

    /// Closing the application: the TV is stopped before the process goes, within a few seconds.
    pub(super) fn shutdown(self: &Arc<Self>) {
        let started = Instant::now();
        let active = self.lock().active.take();
        if let Some(active) = active {
            active.cancel.store(true, Ordering::SeqCst);
            if let Some(controller) = take_controller(&active.slot) {
                self.disconnect_within(controller, EXIT_WAIT);
            }
        }
        // A stop the user asked for earlier may still be on its way to the TV.
        let end = started + EXIT_WAIT;
        while self.stops_in_flight.load(Ordering::SeqCst) > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Closes the controller (which stops the TV, within 3 s) and waits at most `limit`.
    pub(super) fn disconnect_within(&self, controller: Arc<CastController>, limit: Duration) {
        jobs::disconnect_within(controller, limit, || StopTicket::new(&self.stops_in_flight));
    }
}
