//! TV casting on the application side: the list of TVs, starting and stopping, and the cast mode in
//! which the window is a remote control. The network work runs on worker threads (`cast/`) and
//! reports through the event queue; the decisions about what the TV's reports mean are in
//! `cast::Machine`. The transport commands branch here: `cast_command` (keys, wheel, bar buttons),
//! `scrub_to` and `set_volume` (sliders), `on_media_key`, and the track changes.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use lanterna_core::TrackKind;
use lanterna_core::cast::CastPrefs;
use lanterna_core::media::profile::SessionKind;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use crate::app::{App, TIMER_CAST_RECAST, TIMER_CAST_SEARCH, TIMER_CAST_TICK};
use crate::controls::osd::Osd;

use crate::cast::{
    self, Active, CastEvent, CastJob, Effect, Failure, Leave, Machine, Notice, Phase, notice_key,
    phase_key,
};
use crate::input::Command;
use crate::media_session::smtc::MediaKey;
use crate::menus::menu::{CastDeviceItem, CastMenu, SubStyleMenu};
use crate::strings::{self, Key};
use crate::theme;

/// First search after the start of the application.
const FIRST_SEARCH_MS: u32 = 3_000;
/// Searches while not casting.
const SEARCH_EVERY_MS: u32 = 5 * 60 * 1000;
/// Hints and stop detection.
const TICK_MS: u32 = 1_000;
/// Opening the cast button's list searches again when the last search is older than this.
const BUTTON_SEARCH_AGE: Duration = Duration::from_secs(10);
/// Same for the context menu.
const MENU_SEARCH_AGE: Duration = Duration::from_secs(60);
/// A track change casts again after this quiet time (several quick changes make one load).
const RECAST_DEBOUNCE_MS: u32 = 400;
/// What happens to the local playback when the cast ends.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Resume {
    /// Continue playing from this position (the user stopped the cast).
    Play(f64),
    /// Wait there, paused (the cast ended by itself).
    Pause(f64),
    /// Go back to the local state from before the cast: paused or playing as it was, where it is
    /// (the cast never started, or another file is being opened).
    Restore,
    /// Restore playback, but defer automatic translation until the next file loads.
    NewFile,
}

impl App {
    pub(crate) fn cast_active(&self) -> bool {
        self.cast.active.is_some()
    }

    /// The cast button is shown: a TV is known and a castable file is loaded.
    pub(crate) fn cast_available(&self) -> bool {
        self.has_media && self.profile.cast && !self.cast.devices.is_empty()
    }

    /// Duration the bar shows: the TV's while casting, 0 when the open file has no timeline.
    pub(crate) fn view_duration(&self) -> f64 {
        if !self.profile.timeline {
            return 0.0;
        }
        self.cast
            .active
            .as_ref()
            .and_then(|a| a.machine.duration())
            .unwrap_or(self.st.duration)
    }

    // ------------------------------------------------------------------ search

    pub(crate) fn schedule_cast_search(&mut self) {
        // SAFETY: plain timer call on our own window.
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_CAST_SEARCH, FIRST_SEARCH_MS, None);
        }
    }

    pub fn on_cast_search_timer(&mut self) {
        // SAFETY: plain timer call on our own window.
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_CAST_SEARCH, SEARCH_EVERY_MS, None);
        }
        if !self.cast_active() && !self.shutting_down {
            self.search_for_tvs();
        }
    }

    fn search_for_tvs(&mut self) {
        if self.opts.measure {
            return;
        }
        if cast::spawn_search(
            &self.events,
            &self.cast.searching,
            self.settings.cast_known_tvs.clone(),
        ) {
            self.cast.last_search = Some(Instant::now());
        }
    }

    /// The list is about to open: search again unless the last search is recent.
    pub(crate) fn search_before_menu(&mut self, from_button: bool) {
        if self.cast_active() {
            return;
        }
        let age = if from_button {
            BUTTON_SEARCH_AGE
        } else {
            MENU_SEARCH_AGE
        };
        if self.cast.last_search.is_none_or(|t| t.elapsed() >= age) {
            self.search_for_tvs();
        }
    }

    pub(crate) fn cast_menu_state(&self) -> CastMenu {
        let mut devices: Vec<CastDeviceItem> = self
            .cast
            .devices
            .iter()
            .map(|k| CastDeviceItem {
                id: k.id,
                name: k.device.name.clone(),
                model: k.device.model.clone(),
            })
            .collect();
        devices.sort_by_key(|d| d.name.to_lowercase());
        CastMenu {
            devices,
            casting: self.cast_active(),
            searching: self.cast.is_searching(),
        }
    }

    /// The entry that keeps the look of ASS subtitles: shown when the selected track is ASS/SSA and a TV
    /// is being cast to (or could be).
    pub(crate) fn sub_style_menu_state(&self) -> SubStyleMenu {
        let ass = self.st.subtitle_track.is_some_and(|id| {
            self.info.as_ref().is_some_and(|info| {
                info.tracks.iter().any(|t| {
                    t.kind == TrackKind::Subtitle
                        && t.id == id
                        && matches!(t.codec.as_deref(), Some("ass" | "ssa"))
                })
            })
        });
        SubStyleMenu {
            shown: ass && (self.cast_active() || self.cast_available()),
            on: self.cast.keep_sub_style,
            // Known once the first cast has probed the encoders; before that the cast itself falls back.
            no_encoder: self.cast.encoders.get().is_some_and(|caps| !caps.h264),
        }
    }

    /// The choice is kept for the session; while casting the TV plays again from where it is.
    pub(crate) fn toggle_keep_sub_style(&mut self) {
        self.cast.keep_sub_style = !self.cast.keep_sub_style;
        log::info!(
            "cast: keep the subtitle style {}",
            if self.cast.keep_sub_style {
                "on"
            } else {
                "off"
            }
        );
        self.cast_tracks_changed();
    }

    pub(crate) fn cast_menu_action(&mut self, action: crate::menus::menu::Action) {
        use crate::menus::menu::Action;
        match action {
            Action::CastTo(id) => self.start_cast(id),
            Action::CastStop => self.stop_cast(),
            Action::CastSearch => self.search_for_tvs(),
            _ => {}
        }
    }

    // ------------------------------------------------------------------ status

    /// The permanent line over the video: "Casting to <TV> · state".
    pub(crate) fn cast_status_text(&self) -> String {
        match &self.cast.active {
            Some(a) => {
                let state = strings::text(if a.leaving {
                    Key::CastStateWaiting
                } else {
                    phase_key(a.machine.phase())
                });
                strings::text_with(
                    Key::CastStatus,
                    &[("name", a.device.name.as_str()), ("state", state)],
                )
            }
            None => String::new(),
        }
    }

    // ------------------------------------------------------------------ starting

    fn cast_job(
        &self,
        active_id: u64,
        device: &cast::CastDevice,
        path: PathBuf,
        slot: &cast::ControllerSlot,
        cancel: &Arc<std::sync::atomic::AtomicBool>,
        start_at: f64,
    ) -> Option<CastJob> {
        let exe = std::env::current_exe().ok()?;
        let ffmpeg = exe.with_file_name("ffmpeg.exe");
        let title = match self.info.as_ref() {
            Some(info) if self.profile.session == SessionKind::Music => {
                strings::audio_window_title(&self.title, info.artist.as_deref())
            }
            _ => self.title.clone(),
        };
        Some(CastJob {
            lan: Arc::clone(&self.remote.lan),
            id: active_id,
            device: device.clone(),
            owner: self.hwnd.0 as isize,
            exe,
            ffmpeg,
            encoders: Arc::clone(&self.cast.encoders),
            player: self.engine.player(),
            path,
            title,
            start_at,
            prefs: CastPrefs {
                quality: self.settings.cast_quality,
                audio_track: self.st.audio_track,
                sub_track: self.st.subtitle_track,
                keep_sub_style: self.cast.keep_sub_style,
            },
            events: Arc::clone(&self.events),
            slot: Arc::clone(slot),
            cancel: Arc::clone(cancel),
        })
    }

    pub(super) fn start_cast(&mut self, device_id: u64) {
        if self.cast_active() || !self.has_media || self.shutting_down {
            return;
        }
        let Some(known) = self
            .cast
            .devices
            .iter()
            .find(|k| k.id == device_id)
            .cloned()
        else {
            return;
        };
        let Some(path) = self.info.as_ref().map(|i| PathBuf::from(&i.path)) else {
            return;
        };
        let id = self.cast.next_session;
        self.cast.next_session += 1;
        // The state holds the user's volume, never the faded output.
        let volume = self.st.volume;
        // A file that has just ended starts from the beginning on the TV (same rule on every platform).
        let start_at =
            lanterna_core::cast::jobs::start_position(self.st.position, self.st.duration);
        let machine = Machine::new(start_at, self.st.duration);
        let active = Active::new(
            id,
            known.device.clone(),
            path.clone(),
            machine,
            volume.clamp(0.0, 100.0),
            self.st.paused,
        );
        let Some(job) = self.cast_job(
            id,
            &known.device,
            path,
            &active.slot,
            &active.cancel,
            start_at,
        ) else {
            log::warn!("cast: cannot find the program folder");
            self.osd(Osd::error(Key::CastFailed));
            return;
        };
        if !job.ffmpeg.is_file() {
            log::warn!("cast: {} is missing", job.ffmpeg.display());
            self.osd(Osd::error(Key::CastFailed));
            return;
        }
        log::info!(
            "cast: starting on {} ({}) at {:.1} s",
            known.device.name,
            known.device.ip,
            start_at
        );
        // The cast really starts: whoever casts is awake, and a fade gives the volume back.
        self.end_countdown_cancelled("a cast started");
        self.restore_volume();
        // Casting and the speech work compete for the same disk, ffmpeg and graphics card: whatever generates
        // or translates subtitles stops (with its servers), and does not come back by itself.
        self.speech_tell(crate::speech::Input::StopAll);
        self.cancel_subtitle_sync(false);
        self.cast.active = Some(active);
        // The picture stays where it is while the TV plays; the file is not unloaded.
        self.engine.run("pause for casting", |p| p.set_paused(true));
        // SAFETY: plain timer call on our own window.
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_CAST_TICK, TICK_MS, None);
        }
        let recasts = self.cast.active.as_ref().map(|a| Arc::clone(&a.recasts));
        if let Some(recasts) = recasts {
            cast::spawn_start(job, recasts);
        }
        self.show_controls();
        self.sync_bar();
    }

    // ------------------------------------------------------------------ stopping

    /// The user asks to stop: the TV is stopped on a worker and playback resumes here from where it was.
    pub(super) fn stop_cast(&mut self) {
        let Some(active) = self.cast.active.as_mut() else {
            return;
        };
        if active.leaving {
            return;
        }
        active.leaving = true;
        active.cancel.store(true, Ordering::SeqCst);
        let (id, controller) = (active.id, cast::release_controller(&active.slot));
        log::info!("cast: stopping on request");
        cast::stop_in_background(controller, &self.events, id, true);
        self.sync_bar();
    }

    /// Leaves the cast mode. `stop_tv`: the TV still has to be stopped (on a worker).
    fn end_cast(&mut self, resume: Resume, notice: Option<Osd>, stop_tv: bool) {
        let Some(active) = self.cast.active.take() else {
            return;
        };
        // SAFETY: plain timer call on our own window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_CAST_TICK);
            let _ = KillTimer(Some(self.hwnd), TIMER_CAST_RECAST);
        }
        active.cancel.store(true, Ordering::SeqCst);
        if stop_tv {
            cast::stop_in_background(
                cast::release_controller(&active.slot),
                &self.events,
                active.id,
                false,
            );
        }
        log::info!("cast: left the cast mode ({resume:?})");
        match resume {
            Resume::Play(pos) | Resume::Pause(pos) => {
                let play = matches!(resume, Resume::Play(_));
                self.engine.run("resume after casting", move |p| {
                    p.seek_absolute(pos)?;
                    p.set_paused(!play)
                });
            }
            Resume::Restore | Resume::NewFile => {
                let paused = active.was_paused;
                self.engine
                    .run("resume after casting", move |p| p.set_paused(paused));
            }
        }
        // Dropping `active` here gives the PC back its permission to sleep.
        drop(active);
        if let Some(notice) = notice {
            let hold = notice.severity().hold().max(theme::OSD_HOLD_LONG);
            self.osd_for(notice, hold);
        }
        self.sync_bar();
        if resume != Resume::NewFile {
            self.speech_surroundings_changed();
        }
    }

    /// Another file is being opened: the TV stops, the new file plays here.
    pub(crate) fn cast_leave_for_new_file(&mut self) {
        if self.cast_active() {
            self.end_cast(Resume::NewFile, None, true);
        }
    }

    /// A file finished loading: if it is not the one being cast, the cast is over.
    pub(crate) fn cast_file_loaded(&mut self, path: &str) {
        if self
            .cast
            .active
            .as_ref()
            .is_some_and(|a| a.path != std::path::Path::new(path))
        {
            self.cast_leave_for_new_file();
        }
    }

    /// Closing the application: the TV is stopped before the process goes, within a few seconds.
    pub(crate) fn cast_shutdown(&mut self) {
        let started = Instant::now();
        if let Some(active) = self.cast.active.take() {
            active.cancel.store(true, Ordering::SeqCst);
            if let Some(controller) = cast::release_controller(&active.slot) {
                cast::disconnect_within(controller, cast::STOP_WAIT);
            }
        }
        // A stop the user asked for earlier may still be on its way to the TV.
        cast::wait_for_stops(cast::STOP_WAIT.saturating_sub(started.elapsed()));
    }

    // ------------------------------------------------------------------ events

    pub(crate) fn on_cast_event(&mut self, event: CastEvent) {
        let now = Instant::now();
        match event {
            CastEvent::Devices(found, known) => {
                if self.settings.cast_known_tvs != known {
                    self.settings.cast_known_tvs = known;
                    self.save_settings();
                }
                let before = self.cast.devices.len();
                cast::merge_devices(
                    &mut self.cast.devices,
                    found,
                    now,
                    &mut self.cast.next_device_id,
                );
                if self.cast.devices.len() != before {
                    log::info!("cast: {} TV(s) known", self.cast.devices.len());
                }
                self.sync_bar();
            }
            CastEvent::Volume { id, volume } => {
                let Some(active) = self.current_cast(id) else {
                    return;
                };
                if !active.leaving {
                    active.volume = f64::from(volume).min(100.0);
                    self.sync_bar();
                }
            }
            CastEvent::Started { id, reasons } => {
                let Some(active) = self.current_cast(id) else {
                    return;
                };
                active.machine.started(now);
                active.started_once = true;
                if let Some(notice) = cast::plan_notice(&reasons) {
                    self.osd(Osd::warning(notice_key(notice)));
                }
                self.sync_bar();
            }
            CastEvent::Failed { id, failure } => {
                let Some(active) = self.current_cast(id) else {
                    return;
                };
                if active.leaving {
                    // The user already stopped: the stop's own report ends the cast.
                    return;
                }
                let resume = if active.started_once {
                    Resume::Pause(active.machine.position())
                } else {
                    Resume::Restore
                };
                let notice = match failure {
                    Failure::FirewallDeclined => Some(Osd::error(Key::CastFirewallDeclined)),
                    Failure::FirewallError => Some(Osd::error(Key::CastFirewallFailed)),
                    Failure::NotStarted => None,
                    Failure::NoEncoder => Some(Osd::error(Key::CastNoEncoder)),
                    Failure::Other => Some(Osd::error(Key::CastFailed)),
                };
                self.end_cast(resume, notice, true);
            }
            CastEvent::Tv { id, event } => {
                let Some(active) = self.current_cast(id) else {
                    return;
                };
                if active.leaving {
                    return;
                }
                let effects = active.machine.on_tv(event, now);
                self.apply_cast_effects(effects);
                self.sync_bar();
            }
            CastEvent::Stopped { id, position } => {
                let Some(active) = self.current_cast(id) else {
                    return;
                };
                if active.leaving {
                    let pos = position.unwrap_or(active.machine.position());
                    // Playing again, unless it was paused here and the TV was not playing either.
                    let play = !active.was_paused || active.machine.phase() == Phase::Playing;
                    self.end_cast(
                        if play {
                            Resume::Play(pos)
                        } else {
                            Resume::Pause(pos)
                        },
                        None,
                        false,
                    );
                }
            }
        }
    }

    /// The session of the event, when it is the running one.
    fn current_cast(&mut self, id: u64) -> Option<&mut Active> {
        self.cast.active.as_mut().filter(|a| a.id == id)
    }

    pub fn on_cast_tick(&mut self) {
        let Some(active) = self.cast.active.as_mut() else {
            // SAFETY: plain timer call on our own window.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_CAST_TICK);
            }
            return;
        };
        if active.leaving {
            return;
        }
        let effects = active.machine.tick(Instant::now());
        self.apply_cast_effects(effects);
        self.sync_bar();
        self.flush();
    }

    fn apply_cast_effects(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            let Some(active) = self.cast.active.as_ref() else {
                return;
            };
            let position = active.machine.position();
            let duration = active.machine.duration().unwrap_or(self.st.duration);
            match effect {
                // Asking to accept is an instruction, the others say something does not work as it should.
                Effect::Hint(Notice::AcceptHint) => {
                    self.osd_for(Key::CastHintAccept, theme::OSD_HOLD_LONG)
                }
                Effect::Hint(notice) => self.osd(Osd::warning(notice_key(notice))),
                Effect::CommandFailed => self.osd(Osd::error(Key::CastCommandFailed)),
                Effect::Leave(Leave::Ended) => self.end_cast(
                    Resume::Pause((duration - 1.0).max(0.0)),
                    Some(Key::CastEnded.into()),
                    true,
                ),
                Effect::Leave(Leave::StoppedOnTv) => self.end_cast(
                    Resume::Pause(position),
                    Some(Key::CastStoppedOnTv.into()),
                    true,
                ),
                Effect::Leave(Leave::Lost) => self.end_cast(
                    Resume::Pause(position),
                    Some(Osd::error(Key::CastLost)),
                    true,
                ),
                Effect::Leave(Leave::LoadFailed) => self.end_cast(
                    Resume::Pause(position),
                    Some(Osd::error(Key::CastFailed)),
                    true,
                ),
            }
        }
    }

    // ------------------------------------------------------------------ commands

    /// The transport commands of the window act on the TV while casting. True when handled here.
    pub(crate) fn cast_command(&mut self, cmd: &Command) -> bool {
        if !self.cast_active() {
            return false;
        }
        match *cmd {
            Command::TogglePause => self.cast_toggle_pause(),
            Command::SeekSecs(s) => self.cast_seek_relative(s),
            Command::SeekStep(d) => {
                self.cast_seek_relative(f64::from(d) * f64::from(self.settings.seek_step_secs))
            }
            Command::FrameOrMinute(d) => self.cast_seek_relative(f64::from(d) * 60.0),
            Command::VolumeStep(d) => {
                let current = self.cast.active.as_ref().map_or(0.0, |a| a.volume);
                self.cast_set_volume(lanterna_core::step_volume(
                    current,
                    d,
                    self.settings.volume_step,
                    lanterna_core::volume_limit(true),
                ));
            }
            Command::ToggleMute => self.cast_toggle_mute(),
            // Speed, chapters and frame stepping do not exist on the TV.
            Command::SpeedStep(_)
            | Command::SpeedReset
            | Command::NextChapter
            | Command::PreviousChapter
            | Command::FrameStep(_) => {}
            _ => return false,
        }
        true
    }

    /// Media keys and the "now playing" flyout while casting. True when handled here.
    pub(crate) fn cast_media_key(&mut self, key: MediaKey) -> bool {
        if !self.cast_active() {
            return false;
        }
        let controller = self.cast_controller();
        match key {
            MediaKey::Play => controller.into_iter().for_each(|c| c.play()),
            MediaKey::Pause => controller.into_iter().for_each(|c| c.pause()),
            MediaKey::Stop => self.stop_cast(),
            MediaKey::Seek(secs) => self.cast_seek_to(secs),
            MediaKey::Next | MediaKey::Previous => return false,
        }
        true
    }

    fn cast_controller(&self) -> Option<Arc<lanterna_core::CastController>> {
        self.cast
            .active
            .as_ref()
            .and_then(|a| cast::controller_of(&a.slot))
    }

    fn cast_toggle_pause(&mut self) {
        let Some(controller) = self.cast_controller() else {
            return;
        };
        match self.cast.active.as_ref().map(|a| a.machine.phase()) {
            Some(Phase::Playing) => controller.pause(),
            Some(Phase::Paused) => controller.play(),
            _ => {}
        }
    }

    fn cast_seek_relative(&mut self, secs: f64) {
        let Some(active) = self.cast.active.as_ref() else {
            return;
        };
        let target = active.machine.position() + secs;
        self.cast_seek_to(target);
        self.osd(Osd::SeekOffset(secs));
    }

    /// Asks the TV to jump to `secs` (kept inside the file) and shows it at once.
    pub(crate) fn cast_seek_to(&mut self, secs: f64) {
        let Some(controller) = self.cast_controller() else {
            return;
        };
        let Some(active) = self.cast.active.as_mut() else {
            return;
        };
        let end = active
            .machine
            .duration()
            .map_or(f64::MAX, |d| (d - 1.0).max(0.0));
        let target = secs.clamp(0.0, end);
        controller.seek(target);
        active.machine.set_position(target);
        self.scrub = None;
        self.sync_bar();
    }

    /// Volume of the TV, 0 to 100.
    pub(crate) fn cast_set_volume(&mut self, v: f64) {
        let v = v.round().clamp(0.0, 100.0);
        let controller = self.cast_controller();
        let Some(active) = self.cast.active.as_mut() else {
            return;
        };
        active.volume = v;
        if v > 0.0 {
            active.muted_from = None;
        }
        if let Some(c) = controller {
            c.set_volume(v as u8);
        }
        self.sync_bar();
        self.osd(Osd::Volume(v));
    }

    fn cast_toggle_mute(&mut self) {
        let controller = self.cast_controller();
        let Some(active) = self.cast.active.as_mut() else {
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
        if let Some(c) = controller {
            c.set_volume(target as u8);
        }
        self.sync_bar();
        self.osd(if muted { Key::Muted } else { Key::Unmuted });
    }

    /// The audio or subtitle track changed: the TV plays the file again from where it is, with the new choice.
    pub(crate) fn cast_tracks_changed(&mut self) {
        if self.cast.active.as_ref().is_none_or(|a| a.leaving) {
            return;
        }
        // Restarting the timer on every change: the load happens once, with the latest choices.
        // SAFETY: plain timer call on our own window.
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_CAST_RECAST, RECAST_DEBOUNCE_MS, None);
        }
    }

    pub fn on_cast_recast_timer(&mut self) {
        // SAFETY: plain timer call on our own window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_CAST_RECAST);
        }
        let Some(active) = self.cast.active.as_mut() else {
            return;
        };
        if active.leaving {
            return;
        }
        let start_at = active.machine.position();
        // While the controller is still connecting nothing is loaded yet: the start uses these choices.
        if cast::controller_of(&active.slot).is_some() {
            active.machine.reload(Instant::now());
        }
        let (id, device, path, slot, cancel, recasts) = (
            active.id,
            active.device.clone(),
            active.path.clone(),
            Arc::clone(&active.slot),
            Arc::clone(&active.cancel),
            Arc::clone(&active.recasts),
        );
        if let Some(job) = self.cast_job(id, &device, path, &slot, &cancel, start_at) {
            log::info!("cast: tracks changed, casting again from {start_at:.1} s");
            recasts.request(job);
        }
        self.sync_bar();
    }
}
