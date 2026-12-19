//! The state kept by the application: the active cast, the lock and the snapshots handed to Swift.

use super::*;

/// The cast mode of the window: one TV, one file.
pub(super) struct Active {
    pub(super) id: u64,
    pub(super) device: CastDevice,
    /// The file being cast.
    pub(super) path: PathBuf,
    pub(super) title: String,
    pub(super) player: Arc<lc::Player>,
    pub(super) slot: ControllerSlot,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) machine: Machine,
    /// Volume of the TV as shown on the bar, 0 to 100.
    pub(super) volume: f64,
    /// The volume before muting, when muted from the window.
    pub(super) muted_from: Option<f64>,
    /// A stop requested by the user is under way.
    pub(super) leaving: bool,
    /// The TV was told to load the file at least once (a later failure is a re-cast failing).
    pub(super) started_once: bool,
    /// The local playback was paused when the cast began (restored when it ends without the TV playing).
    pub(super) was_paused: bool,
    /// The casts of this session, one at a time.
    pub(super) recasts: Arc<Recasts>,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) devices: Vec<KnownDevice>,
    pub(super) next_device_id: u64,
    pub(super) next_session: u64,
    pub(super) active: Option<Active>,
    /// Quality, remembered from the last start for re-casts.
    pub(super) quality: CastQuality,
}

/// What an event changed, to tell the observer once the lock is released.
#[derive(Default)]
pub(super) struct Outcome {
    pub(super) changed: bool,
    pub(super) notices: Vec<CastNotice>,
    pub(super) left: Option<CastLeft>,
    pub(super) known: Option<Vec<KnownTv>>,
}

/// How long closing the application waits for the TV to be stopped.
pub(super) const EXIT_WAIT: Duration = Duration::from_millis(3200);

pub(crate) struct Shared {
    pub(super) state: Mutex<State>,
    pub(super) observer: Arc<dyn CastObserver>,
    pub(super) searching: Arc<AtomicBool>,
    /// The last number given to a snapshot or a leave (always taken with the state lock held).
    pub(super) seq: std::sync::atomic::AtomicU64,
    pub(super) encoders: Arc<OnceLock<EncoderCaps>>,
    pub(super) ffmpeg: PathBuf,
    /// The addresses to search from (the interfaces of this Mac; replaced in tests).
    pub(super) adapters: Box<dyn Fn() -> Vec<Ipv4Addr> + Send + Sync>,
    pub(super) stops_in_flight: Arc<std::sync::atomic::AtomicUsize>,
}

impl Shared {
    pub(super) fn new(
        observer: Arc<dyn CastObserver>,
        ffmpeg: PathBuf,
        adapters: Box<dyn Fn() -> Vec<Ipv4Addr> + Send + Sync>,
    ) -> Arc<Shared> {
        Arc::new(Shared {
            state: Mutex::new(State {
                next_device_id: 1,
                next_session: 1,
                ..State::default()
            }),
            observer,
            searching: Arc::new(AtomicBool::new(false)),
            seq: std::sync::atomic::AtomicU64::new(0),
            encoders: Arc::new(OnceLock::new()),
            ffmpeg,
            adapters,
            stops_in_flight: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        })
    }

    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn snapshot_of(&self, state: &State) -> CastSnapshot {
        let mut devices: Vec<CastDeviceItem> = state
            .devices
            .iter()
            .map(|k| CastDeviceItem {
                id: k.id,
                name: k.device.name.clone(),
                model: k.device.model.clone(),
            })
            .collect();
        devices.sort_by_key(|d| d.name.to_lowercase());
        let session = state.active.as_ref().map(|a| CastSessionInfo {
            device_name: a.device.name.clone(),
            phase: if a.leaving {
                CastPhase::Waiting
            } else {
                CastPhase::from(a.machine.phase())
            },
            position: a.machine.position(),
            duration: a.machine.duration().unwrap_or(0.0),
            volume: a.volume,
            muted: a.muted_from.is_some(),
            leaving: a.leaving,
        });
        CastSnapshot {
            devices,
            searching: self.searching.load(Ordering::SeqCst),
            session,
            seq: self.seq.fetch_add(1, Ordering::SeqCst) + 1,
        }
    }

    pub(crate) fn snapshot(&self) -> CastSnapshot {
        self.snapshot_of(&self.lock())
    }

    /// Tells the observer what `outcome` says, after the lock is released.
    pub(super) fn publish(&self, outcome: Outcome) {
        if let Some(known) = outcome.known {
            self.observer.on_known_tvs(known);
        }
        for notice in outcome.notices {
            self.observer.on_notice(notice);
        }
        if let Some(left) = outcome.left {
            self.observer.on_left(left);
        }
        if outcome.changed {
            self.observer.on_snapshot(self.snapshot());
        }
    }

    // ------------------------------------------------------------------ search

    /// Starts a search on a worker thread unless one is running. True when it started.
    pub(crate) fn spawn_search(self: &Arc<Self>, known: Vec<CoreKnownTv>) -> bool {
        if self.searching.swap(true, Ordering::SeqCst) {
            return false;
        }
        // The guard clears the flag on every path: a normal end, a panic, or a thread that never
        // started (the closure is dropped with it).
        let guard = SearchGuard(Arc::clone(&self.searching));
        let me = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("lanterna-cast-search".into())
            .spawn(move || {
                let adapters = (me.adapters)();
                log::info!("cast: searching for TVs from {adapters:?}");
                let (devices, known) = discover(&adapters, &known, true);
                log::info!(
                    "cast: found {} TV(s): {:?}",
                    devices.len(),
                    devices.iter().map(|d| d.name.as_str()).collect::<Vec<_>>()
                );
                // The flag goes before the result, so the snapshot of the result says "not searching".
                drop(guard);
                me.on_event(CastEvent::Devices(devices, known));
            });
        if let Err(e) = spawned {
            log::warn!("cast: cannot start the search thread: {e}");
            return false;
        }
        self.observer.on_snapshot(self.snapshot());
        true
    }

    // ------------------------------------------------------------------ events

    pub(super) fn on_event(self: &Arc<Self>, event: CastEvent) {
        let outcome = {
            let mut state = self.lock();
            self.apply(&mut state, event)
        };
        self.publish(outcome);
    }

    pub(super) fn apply(self: &Arc<Self>, state: &mut State, event: CastEvent) -> Outcome {
        let now = Instant::now();
        let mut out = Outcome::default();
        match event {
            CastEvent::Devices(found, known) => {
                let before = state.devices.len();
                let (mut next_id, mut devices) =
                    (state.next_device_id, std::mem::take(&mut state.devices));
                merge_devices(&mut devices, found, now, &mut next_id);
                state.devices = devices;
                state.next_device_id = next_id;
                if state.devices.len() != before {
                    log::info!("cast: {} TV(s) known", state.devices.len());
                }
                out.known = Some(known.into_iter().map(KnownTv::from).collect());
                out.changed = true;
            }
            CastEvent::Volume { id, volume } => {
                if let Some(active) = current(state, id).filter(|a| !a.leaving) {
                    active.volume = f64::from(volume).min(100.0);
                    out.changed = true;
                }
            }
            CastEvent::Started { id, reasons } => {
                if let Some(active) = current(state, id) {
                    active.machine.started(now);
                    active.started_once = true;
                    out.notices
                        .extend(plan_notice(&reasons).map(CastNotice::from));
                    out.changed = true;
                }
            }
            CastEvent::Failed { id, failure } => {
                let Some(active) = current(state, id) else {
                    return out;
                };
                if active.leaving {
                    // The user already stopped: the stop's own report ends the cast.
                    return out;
                }
                let (resume, position) = if active.started_once {
                    (CastResume::Pause, active.machine.position())
                } else {
                    (CastResume::Restore, 0.0)
                };
                let notice = match failure {
                    Failure::NoEncoder => CastNotice::NoEncoder,
                    Failure::Other => CastNotice::Failed,
                };
                out.left = self.end_cast(state, resume, position, Some(notice), true);
                out.changed = true;
            }
            CastEvent::Tv { id, event } => {
                let Some(active) = current(state, id) else {
                    return out;
                };
                if active.leaving {
                    return out;
                }
                let effects = active.machine.on_tv(event, now);
                self.apply_effects(state, effects, &mut out);
                out.changed = true;
            }
            CastEvent::Stopped { id, position } => {
                let Some(active) = current(state, id) else {
                    return out;
                };
                if active.leaving {
                    let pos = position.unwrap_or(active.machine.position());
                    // Playing again, unless it was paused here and the TV was not playing either.
                    let play = !active.was_paused || active.machine.phase() == Phase::Playing;
                    out.left = self.end_cast(
                        state,
                        if play {
                            CastResume::Play
                        } else {
                            CastResume::Pause
                        },
                        pos,
                        None,
                        false,
                    );
                    out.changed = true;
                }
            }
        }
        out
    }

    pub(super) fn apply_effects(
        self: &Arc<Self>,
        state: &mut State,
        effects: Vec<Effect>,
        out: &mut Outcome,
    ) {
        for effect in effects {
            let Some(active) = state.active.as_ref() else {
                return;
            };
            let position = active.machine.position();
            let duration = active.machine.duration().unwrap_or(0.0);
            let leave = |me: &Arc<Self>, state: &mut State, resume, pos, notice| {
                me.end_cast(state, resume, pos, Some(notice), true)
            };
            match effect {
                Effect::Hint(notice) => out.notices.push(notice.into()),
                Effect::CommandFailed => out.notices.push(CastNotice::CommandFailed),
                Effect::Leave(Leave::Ended) => {
                    out.left = leave(
                        self,
                        state,
                        CastResume::Pause,
                        (duration - 1.0).max(0.0),
                        CastNotice::Ended,
                    )
                }
                Effect::Leave(Leave::StoppedOnTv) => {
                    out.left = leave(
                        self,
                        state,
                        CastResume::Pause,
                        position,
                        CastNotice::StoppedOnTv,
                    )
                }
                Effect::Leave(Leave::Lost) => {
                    out.left = leave(self, state, CastResume::Pause, position, CastNotice::Lost)
                }
                Effect::Leave(Leave::LoadFailed) => {
                    out.left = leave(self, state, CastResume::Pause, position, CastNotice::Failed)
                }
            }
            out.changed = true;
        }
    }

    /// Leaves the cast mode. `stop_tv`: the TV still has to be stopped (on a worker).
    pub(super) fn end_cast(
        self: &Arc<Self>,
        state: &mut State,
        resume: CastResume,
        position: f64,
        notice: Option<CastNotice>,
        stop_tv: bool,
    ) -> Option<CastLeft> {
        let active = state.active.take()?;
        active.cancel.store(true, Ordering::SeqCst);
        if stop_tv {
            self.stop_in_background(take_controller(&active.slot), active.id, false);
        }
        log::info!("cast: left the cast mode ({resume:?} at {position:.1} s)");
        Some(CastLeft {
            resume,
            position,
            was_paused: active.was_paused,
            notice,
            seq: self.seq.fetch_add(1, Ordering::SeqCst) + 1,
        })
    }

    /// Stops the TV and closes the controller on a worker thread. With `report`, tells the window
    /// where the TV was as soon as the stop went out.
    pub(super) fn stop_in_background(
        self: &Arc<Self>,
        controller: Option<Arc<CastController>>,
        id: u64,
        report: bool,
    ) {
        let me = Arc::clone(self);
        jobs::stop_in_background(
            controller,
            StopTicket::new(&self.stops_in_flight),
            move |position| {
                if report {
                    me.on_event(CastEvent::Stopped { id, position });
                }
            },
        );
    }

    // ------------------------------------------------------------------ ticker

    /// Once a second while casting: hints and stop detection. False when the session is over.
    pub(super) fn tick(self: &Arc<Self>, id: u64) -> bool {
        let outcome = {
            let mut state = self.lock();
            let Some(active) = current(&mut state, id) else {
                return false;
            };
            if active.leaving {
                return true;
            }
            let effects = active.machine.tick(Instant::now());
            let mut out = Outcome::default();
            self.apply_effects(&mut state, effects, &mut out);
            out
        };
        self.publish(outcome);
        true
    }
}

pub(super) fn current(state: &mut State, id: u64) -> Option<&mut Active> {
    state.active.as_mut().filter(|a| a.id == id)
}
