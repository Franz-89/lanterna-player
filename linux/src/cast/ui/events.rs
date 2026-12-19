//! The events of the cast worker threads, as the main loop handles them.

use super::*;

impl Inner {
    // ------------------------------------------------------------------ events

    pub(crate) fn on_cast_event(self: &Rc<Self>, event: CastEvent) {
        let now = Instant::now();
        match event {
            CastEvent::Devices(found, known) => {
                let mut settings = self.controller.settings();
                if settings.cast_known_tvs != known {
                    settings.cast_known_tvs = known;
                    self.controller.update_settings(settings);
                }
                let (before, after) = {
                    let mut c = self.cast.borrow_mut();
                    let before = c.devices.len();
                    let cast::CastState {
                        devices,
                        next_device_id,
                        ..
                    } = &mut *c;
                    cast::merge_devices(devices, found, now, next_device_id);
                    (before, devices.len())
                };
                if before != after {
                    log::info!("cast: {after} TV(s) known");
                }
                self.sync_bar();
                self.refresh_cast_menus();
            }
            CastEvent::Volume { id, volume } => {
                let applied = self.with_cast(id, |a| {
                    let apply = !a.leaving;
                    if apply {
                        a.volume = f64::from(volume).min(100.0);
                    }
                    apply
                });
                if applied == Some(true) {
                    self.sync_bar();
                }
            }
            CastEvent::Started { id, reasons } => {
                let found = self.with_cast(id, |a| {
                    a.machine.started(now);
                    a.started_once = true;
                });
                if found.is_none() {
                    return;
                }
                if let Some(notice) = cast::plan_notice(&reasons) {
                    let key = cast::notice_key(notice);
                    self.osd_warning(move || i18n::text(key).to_owned());
                }
                self.sync_bar();
            }
            CastEvent::Failed { id, failure } => {
                // The user already stopped: the stop's own report ends the cast.
                let Some(Some(resume)) = self.with_cast(id, |a| {
                    (!a.leaving).then(|| {
                        if a.started_once {
                            Resume::Pause(a.machine.position())
                        } else {
                            Resume::Restore
                        }
                    })
                }) else {
                    return;
                };
                let notice = match failure {
                    Failure::NoEncoder => Key::CastNoEncoder,
                    Failure::NoFfmpeg => Key::CastNoFfmpeg,
                    Failure::Other => Key::CastFailed,
                };
                self.end_cast(resume, Some((notice, Severity::Error)), true);
            }
            CastEvent::Tv { id, event } => {
                let Some(Some(effects)) =
                    self.with_cast(id, |a| (!a.leaving).then(|| a.machine.on_tv(event, now)))
                else {
                    return;
                };
                self.apply_cast_effects(effects);
                self.sync_bar();
            }
            CastEvent::Stopped { id, position } => {
                let resume = self.with_cast(id, |a| {
                    a.leaving.then(|| {
                        let pos = position.unwrap_or(a.machine.position());
                        // Playing again, unless it was paused here and the TV was not playing either.
                        let play = !a.was_paused || a.machine.phase() == Phase::Playing;
                        if play {
                            Resume::Play(pos)
                        } else {
                            Resume::Pause(pos)
                        }
                    })
                });
                if let Some(Some(resume)) = resume {
                    self.end_cast(resume, None, false);
                }
            }
        }
    }

    /// About once a second while casting: hints and stop detection. Ends when the session does.
    pub(crate) fn on_cast_tick(self: &Rc<Self>, id: u64) -> glib::ControlFlow {
        let effects = {
            let mut c = self.cast.borrow_mut();
            match c.active.as_mut().filter(|a| a.id == id) {
                None => return glib::ControlFlow::Break,
                Some(a) if a.leaving => return glib::ControlFlow::Continue,
                Some(a) => a.machine.tick(Instant::now()),
            }
        };
        self.apply_cast_effects(effects);
        self.sync_bar();
        glib::ControlFlow::Continue
    }

    fn apply_cast_effects(self: &Rc<Self>, effects: Vec<Effect>) {
        for effect in effects {
            let Some((position, duration)) = self.cast.borrow().active.as_ref().map(|a| {
                (
                    a.machine.position(),
                    a.machine
                        .duration()
                        .unwrap_or_else(|| self.controller.state().duration),
                )
            }) else {
                return;
            };
            match effect {
                // Asking to accept is an instruction, the others say something does not work as it
                // should.
                Effect::Hint(Notice::AcceptHint) => {
                    self.osd_key(Key::CastHintAccept, theme::OSD_HOLD_LONG)
                }
                Effect::Hint(notice) => {
                    let key = notice_key(notice);
                    self.osd_warning(move || i18n::text(key).to_owned())
                }
                Effect::CommandFailed => {
                    self.osd_error(|| i18n::text(Key::CastCommandFailed).to_owned())
                }
                Effect::Leave(Leave::Ended) => self.end_cast(
                    Resume::Pause((duration - 1.0).max(0.0)),
                    Some((Key::CastEnded, Severity::Info)),
                    true,
                ),
                Effect::Leave(Leave::StoppedOnTv) => self.end_cast(
                    Resume::Pause(position),
                    Some((Key::CastStoppedOnTv, Severity::Info)),
                    true,
                ),
                Effect::Leave(Leave::Lost) => self.end_cast(
                    Resume::Pause(position),
                    Some((Key::CastLost, Severity::Error)),
                    true,
                ),
                Effect::Leave(Leave::LoadFailed) => self.end_cast(
                    Resume::Pause(position),
                    Some((Key::CastFailed, Severity::Error)),
                    true,
                ),
            }
        }
    }
}
