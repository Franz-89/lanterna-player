//! TV casting on the window side: the list of TVs, starting and stopping, and the cast mode in
//! which the window is a remote control. The network work runs on worker threads (`cast.rs`) and
//! reports through [`cast::Events`]; the decisions about what the TV's reports mean are in
//! `cast::Machine`. The transport commands branch here: `cast_command` (keys, wheel, bar buttons),
//! `cast_seek_to` and `cast_set_volume` (sliders), `cast_media_key` (media keys), and the track
//! changes.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::cast::CastPrefs;

use crate::app::state::{Inner, alive};
use crate::cast::{
    self, Active, CastEvent, CastJob, Effect, Failure, Leave, Machine, MediaKey, Phase, SleepGuard,
};
use crate::controls::layout::WidgetId;
use crate::controls::notice::Severity;
use crate::i18n;
use crate::i18n::Key;
use crate::input::{self, Command};
use crate::menus::{CastDeviceItem, CastMenu, SubStyleMenu};
use crate::{theme, window};

/// First search after the start of the application.
const FIRST_SEARCH: Duration = Duration::from_secs(3);
/// Searches while not casting.
const SEARCH_EVERY: Duration = Duration::from_secs(5 * 60);
/// Hints and stop detection.
const TICK: Duration = Duration::from_secs(1);
/// Opening the cast button's list searches again when the last search is older than this.
const BUTTON_SEARCH_AGE: Duration = Duration::from_secs(10);
/// Same for the menus.
const MENU_SEARCH_AGE: Duration = Duration::from_secs(60);
/// A track change casts again after this quiet time (several quick changes make one load).
const RECAST_DEBOUNCE: Duration = Duration::from_millis(400);
/// Closing the application waits this long for the TV to be stopped.
const EXIT_WAIT: Duration = Duration::from_millis(3200);
/// The same wait when the session ends: the cleanup deadline (3 s) is already running.
const SESSION_END_WAIT: Duration = Duration::from_millis(1000);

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
}

impl Inner {
    /// Connects the cast mode to the main loop: the events of the worker threads, the media keys
    /// and the periodic search. Call once, on the main thread.
    pub(crate) fn install_cast(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        cast::set_sink({
            let weak = weak.clone();
            move |event| alive(&weak, |i| i.on_cast_event(event))
        });
        cast::set_remote(move |key| {
            let mut taken = false;
            alive(&weak, |i| taken = i.cast_media_key(key));
            taken
        });
        // Not in `--measure` runs: no network traffic while the start-up is timed.
        if self.controller.persists() {
            self.schedule_cast_search(FIRST_SEARCH);
        }
    }

    pub(crate) fn cast_active(&self) -> bool {
        self.cast.borrow().active.is_some()
    }

    /// The cast button is shown: a TV is known and a file is loaded.
    fn cast_available(&self) -> bool {
        self.s.borrow().wanted && !self.cast.borrow().devices.is_empty()
    }

    /// Duration the bar shows: the TV's while casting.
    pub(crate) fn view_duration(&self) -> f64 {
        self.cast
            .borrow()
            .active
            .as_ref()
            .and_then(|a| a.machine.duration())
            .unwrap_or_else(|| self.controller.state().duration)
    }

    /// What the bar shows of the TV while casting: position, pause state, volume and mute.
    pub(crate) fn cast_bar_overrides(&self) -> Option<CastBar> {
        let c = self.cast.borrow();
        let a = c.active.as_ref()?;
        Some(CastBar {
            position: a.machine.position(),
            duration: a.machine.duration(),
            paused: a.machine.phase() == Phase::Paused,
            volume: a.volume,
            muted: a.muted_from.is_some(),
        })
    }

    pub(crate) fn cast_bar_flags(&self) -> (bool, bool) {
        (self.cast_available(), self.cast_active())
    }

    pub(crate) fn osd_key(self: &Rc<Self>, key: Key, hold: Duration) {
        self.osd(move || i18n::text(key).to_owned(), hold);
    }

    /// Runs `f` on the running session `id`, if it is the current one.
    fn with_cast<R>(&self, id: u64, f: impl FnOnce(&mut Active) -> R) -> Option<R> {
        self.cast
            .borrow_mut()
            .active
            .as_mut()
            .filter(|a| a.id == id)
            .map(f)
    }

    // ------------------------------------------------------------------ search

    fn schedule_cast_search(self: &Rc<Self>, after: Duration) {
        let weak = Rc::downgrade(self);
        let id =
            glib::timeout_add_local_once(after, move || alive(&weak, |i| i.on_cast_search_timer()));
        if let Some(old) = self.cast.borrow_mut().search_timer.replace(id) {
            old.remove();
        }
    }

    fn on_cast_search_timer(self: &Rc<Self>) {
        self.cast.borrow_mut().search_timer = None;
        self.schedule_cast_search(SEARCH_EVERY);
        if !self.cast_active() {
            self.search_for_tvs();
        }
    }

    fn search_for_tvs(self: &Rc<Self>) {
        if !self.controller.persists() || self.cast.borrow().closed {
            return;
        }
        let known = self.controller.settings().cast_known_tvs;
        let started = {
            let c = self.cast.borrow();
            cast::spawn_search(&self.cast_events, &c.searching, known)
        };
        if started {
            self.cast.borrow_mut().last_search = Some(Instant::now());
            self.refresh_cast_menu();
        }
    }

    /// The "Search again" entry.
    pub(crate) fn search_again(self: &Rc<Self>) {
        self.search_for_tvs();
    }

    /// A list of TVs is about to open: search again unless the last search is recent.
    pub(crate) fn search_before_menu(self: &Rc<Self>, from_button: bool) {
        if self.cast_active() {
            return;
        }
        let age = if from_button {
            BUTTON_SEARCH_AGE
        } else {
            MENU_SEARCH_AGE
        };
        if self
            .cast
            .borrow()
            .last_search
            .is_none_or(|t| t.elapsed() >= age)
        {
            self.search_for_tvs();
        }
    }

    pub(crate) fn cast_menu_state(&self) -> CastMenu {
        let c = self.cast.borrow();
        let mut devices: Vec<CastDeviceItem> = c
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
            casting: c.active.is_some(),
            searching: c.is_searching(),
        }
    }

    /// The entry that keeps the look of ASS subtitles: shown when the selected track is ASS/SSA and
    /// a TV is being cast to (or could be).
    pub(crate) fn sub_style_menu_state(&self) -> SubStyleMenu {
        let ass = self.controller.state().subtitle_track.is_some_and(|id| {
            self.controller.tracks().iter().any(|t| {
                t.kind == lanterna_core::TrackKind::Subtitle
                    && t.id == id
                    && matches!(t.codec.as_deref(), Some("ass" | "ssa"))
            })
        });
        let c = self.cast.borrow();
        SubStyleMenu {
            shown: ass && (c.active.is_some() || self.cast_available()),
            on: c.keep_sub_style,
            // Known once the first cast has probed the encoders; before that the cast itself falls back.
            no_encoder: c.encoders.get().is_some_and(|caps| !caps.h264)
                || c.burn_filter.get() == Some(&false),
        }
    }

    /// The choice is kept for the session; while casting the TV plays again from where it is.
    pub(crate) fn toggle_keep_sub_style(self: &Rc<Self>) {
        {
            let mut c = self.cast.borrow_mut();
            c.keep_sub_style = !c.keep_sub_style;
            log::info!(
                "cast: keep the subtitle style {}",
                if c.keep_sub_style { "on" } else { "off" }
            );
        }
        self.cast_tracks_changed();
    }

    /// The cast button was clicked (or activated from the keyboard): the list opens at it.
    pub(crate) fn cast_button_pressed(self: &Rc<Self>) {
        let bar = self.bar_rect();
        let Some(r) = self
            .layer
            .read(|m| m.bar.widget(WidgetId::Cast).map(|w| w.rect))
        else {
            return;
        };
        self.popup_cast_menu(gdk::Rectangle::new(
            (bar.x + r.x) as i32,
            (bar.y + r.y) as i32,
            r.w as i32,
            r.h as i32,
        ));
    }

    /// Rebuilds the menus that list the TVs (the context menu only when it is not open).
    fn refresh_cast_menus(self: &Rc<Self>) {
        self.refresh_cast_menu();
        if !self.s.borrow().popover_open {
            self.refresh_menu();
        }
    }

    // ------------------------------------------------------------------ status

    /// The permanent line over the video: "Casting to <TV> · state".
    pub(crate) fn cast_status_text(&self) -> String {
        match &self.cast.borrow().active {
            Some(a) => {
                let state = i18n::text(if a.leaving {
                    Key::CastStateWaiting
                } else {
                    a.machine.phase().key()
                });
                i18n::cast_status(&a.device.name, state)
            }
            None => String::new(),
        }
    }

    // ------------------------------------------------------------------ starting

    fn cast_job(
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
            None => window::title_for(Some(&gtk::gio::File::for_path(&path))),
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
        }
    }

    pub(crate) fn start_cast(self: &Rc<Self>, device_id: u64) {
        if self.cast_active() || !self.s.borrow().wanted || self.cast.borrow().closed {
            return;
        }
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
        // Near the end (the limit the resume uses) the TV starts from the beginning.
        let start_at =
            if lanterna_core::ResumeRules::default().is_near_end(st.position, st.duration) {
                0.0
            } else {
                st.position
            };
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
            st.volume.clamp(0.0, 100.0),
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

    // ------------------------------------------------------------------ stopping

    /// The user asks to stop: the TV is stopped on a worker and playback resumes here from where it was.
    pub(crate) fn stop_cast(self: &Rc<Self>) {
        let stopping = {
            let mut c = self.cast.borrow_mut();
            let Some(active) = c.active.as_mut().filter(|a| !a.leaving) else {
                return;
            };
            active.leaving = true;
            active.cancel.store(true, Ordering::SeqCst);
            (active.id, cast::release_controller(&active.slot))
        };
        log::info!("cast: stopping on request");
        cast::stop_in_background(stopping.1, &self.cast_events, stopping.0, true);
        self.sync_bar();
    }

    /// Leaves the cast mode. `stop_tv`: the TV still has to be stopped (on a worker). `notice` says
    /// why, with how serious that is.
    fn end_cast(self: &Rc<Self>, resume: Resume, notice: Option<(Key, Severity)>, stop_tv: bool) {
        let active = {
            let mut c = self.cast.borrow_mut();
            if let Some(timer) = c.recast_timer.take() {
                timer.remove();
            }
            c.active.take()
        };
        let Some(active) = active else { return };
        active.cancel.store(true, Ordering::SeqCst);
        if stop_tv {
            cast::stop_in_background(
                cast::release_controller(&active.slot),
                &self.cast_events,
                active.id,
                false,
            );
        }
        log::info!("cast: left the cast mode ({resume:?})");
        match resume {
            Resume::Play(pos) | Resume::Pause(pos) => {
                self.controller.seek_exact(pos);
                self.controller
                    .set_paused(!matches!(resume, Resume::Play(_)));
            }
            Resume::Restore => self.controller.set_paused(active.was_paused),
        }
        // Dropping `active` here gives the computer back its permission to suspend.
        drop(active);
        if let Some((key, severity)) = notice {
            // Even a plain one (the video ended) stays long enough to be read.
            let hold = severity.hold().max(theme::OSD_HOLD_LONG);
            self.osd_as(severity, move || i18n::text(key).to_owned(), hold);
        }
        self.sync_bar();
        self.refresh_cast_menus();
        self.schedule_idle();
    }

    /// Another file is being opened: the TV stops, the new file plays here.
    pub(crate) fn cast_leave_for_new_file(self: &Rc<Self>) {
        if self.cast_active() {
            self.end_cast(Resume::Restore, None, true);
        }
    }

    /// A file finished loading: if it is not the one being cast, the cast is over.
    pub(crate) fn cast_file_loaded(self: &Rc<Self>, path: &str) {
        let other = self
            .cast
            .borrow()
            .active
            .as_ref()
            .is_some_and(|a| a.path != Path::new(path));
        if other {
            self.cast_leave_for_new_file();
        }
    }

    /// Closing the application: the TV is stopped before the process goes, within a few seconds.
    pub(crate) fn cast_shutdown(&self, session_ending: bool) {
        let limit = if session_ending {
            SESSION_END_WAIT
        } else {
            EXIT_WAIT
        };
        let started = Instant::now();
        let active = {
            let mut c = self.cast.borrow_mut();
            c.closed = true;
            for timer in [c.search_timer.take(), c.recast_timer.take()]
                .into_iter()
                .flatten()
            {
                timer.remove();
            }
            c.active.take()
        };
        if let Some(active) = active {
            active.cancel.store(true, Ordering::SeqCst);
            if let Some(controller) = cast::release_controller(&active.slot) {
                cast::disconnect_within(controller, limit);
            }
        }
        // A stop the user asked for earlier may still be on its way to the TV.
        cast::wait_for_stops(limit.saturating_sub(started.elapsed()));
    }

    // ------------------------------------------------------------------ events

    pub(super) fn on_cast_event(self: &Rc<Self>, event: CastEvent) {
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
                if let Some(key) = cast::plan_notice(&reasons) {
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
    fn on_cast_tick(self: &Rc<Self>, id: u64) -> glib::ControlFlow {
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
                Effect::Hint(Key::CastHintAccept) => {
                    self.osd_key(Key::CastHintAccept, theme::OSD_HOLD_LONG)
                }
                Effect::Hint(key) => self.osd_warning(move || i18n::text(key).to_owned()),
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
                self.cast_set_volume(input::stepped_volume(current, d, settings.volume_step));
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
    pub(super) fn cast_media_key(self: &Rc<Self>, key: MediaKey) -> bool {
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

/// What the bar shows while a TV plays the file.
pub(crate) struct CastBar {
    pub position: f64,
    pub duration: Option<f64>,
    pub paused: bool,
    pub volume: f64,
    pub muted: bool,
}
