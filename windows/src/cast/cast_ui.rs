//! TV casting on the application side: the list of TVs, starting and stopping, and the cast mode in
//! which the window is a remote control. The cast mode is the core's `cast::session::Cast`: what happens
//! here goes in as calls and inputs, and `carry_out` does what it asks. The transport commands branch here: `cast_command` (keys, wheel, bar buttons),
//! `scrub_to` and `set_volume` (sliders), `on_media_key`, and the track changes.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use lanterna_core::cast::machine::Notice;
use lanterna_core::cast::session::{
    CastEvent, Here, Input, Left, Local, LocalPlayer, Message, Outcome, Request, Resume, STOP_WAIT,
};
use lanterna_core::cast::{CastPrefs, local_ip_towards};
use lanterna_core::media::profile::SessionKind;
use lanterna_core::{PlaybackState, TrackKind};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use crate::app::{App, TIMER_CAST_RECAST, TIMER_CAST_SEARCH, TIMER_CAST_TICK};
use crate::controls::osd::Osd;

use crate::cast::{LanUse, adapters, firewall_access, message_osd, phase_key};
use crate::input::Command;
use crate::media_session::smtc::MediaKey;
use crate::menus::menu::{CastDeviceItem, CastMenu, SubStyleMenu};
use crate::platform::sleep_guard::{Hold, SleepGuard};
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

impl App {
    pub(crate) fn cast_active(&self) -> bool {
        self.cast.mode.is_casting()
    }

    /// A command of the user has an effect: always here, on a TV only while it is connected.
    pub(crate) fn commands_work(&self) -> bool {
        !self.cast_active() || self.cast.mode.takes_commands()
    }

    /// The cast button is shown: a TV is known and a castable file is loaded.
    pub(crate) fn cast_available(&self) -> bool {
        self.has_media && self.profile.cast && !self.cast.mode.tvs.is_empty()
    }

    /// Duration the bar shows: the TV's while casting, 0 when the open file has no timeline.
    pub(crate) fn view_duration(&self) -> f64 {
        if !self.profile.timeline {
            return 0.0;
        }
        self.cast
            .mode
            .view()
            .and_then(|v| v.duration)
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
        if self.settings.cast_auto_search && !self.cast_active() && !self.shutting_down {
            self.search_for_tvs();
        }
    }

    fn search_for_tvs(&mut self) {
        if self.opts.measure {
            return;
        }
        let known = self.settings.cast_known_tvs.clone();
        self.cast.mode.search(known, false, || {
            adapters::usable_addresses(&adapters::local_adapters())
        });
    }

    /// The list is about to open: search again unless the last search is recent. The context menu also opens for
    /// other reasons than casting, so it searches only when Lanterna may look for TVs by itself.
    pub(crate) fn search_before_menu(&mut self, from_button: bool) {
        if self.cast_active() || !(from_button || self.settings.cast_auto_search) {
            return;
        }
        let age = if from_button {
            BUTTON_SEARCH_AGE
        } else {
            MENU_SEARCH_AGE
        };
        if self.cast.mode.tvs.search_is_older_than(age) {
            self.search_for_tvs();
        }
    }

    pub(crate) fn cast_menu_state(&self) -> CastMenu {
        let devices = self.cast.mode.tvs.list();
        CastMenu {
            devices: devices
                .into_iter()
                .map(|tv| CastDeviceItem {
                    id: tv.id,
                    name: tv.name,
                    model: tv.model,
                })
                .collect(),
            casting: self.cast_active(),
            searching: self.cast.mode.tvs.is_searching(),
            never_searched: self.cast.mode.tvs.never_searched(),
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
            no_encoder: self.cast.mode.cannot_burn_subtitles(),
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
        match (self.cast.mode.view(), self.cast.mode.device()) {
            (Some(view), Some(device)) => strings::text_with(
                Key::CastStatus,
                &[
                    ("name", device.name.as_str()),
                    ("state", strings::text(phase_key(view.phase))),
                ],
            ),
            _ => String::new(),
        }
    }

    // ------------------------------------------------------------------ starting

    /// The state a cast starts from. A file that has just loaded for the TV is told here before its own
    /// state, so that one is read from the player.
    fn cast_state(&self) -> PlaybackState {
        let follows = self.cast.mode.tv_for_next().is_some();
        let player = self.engine.player().filter(|_| follows);
        player.map_or_else(|| self.st.clone(), |p| p.state())
    }

    fn cast_prefs(&self) -> CastPrefs {
        let st = self.cast_state();
        CastPrefs {
            quality: self.settings.cast_quality,
            audio_track: st.audio_track,
            sub_track: st.subtitle_track,
            keep_sub_style: self.cast.keep_sub_style,
        }
    }

    /// What to cast to the TV `device_id`: the open file, from where it is.
    fn cast_request(&self, device_id: u64) -> Option<Request> {
        let device = self.cast.mode.tvs.device(device_id)?.clone();
        let info = self.info.as_ref()?;
        let title = if self.profile.session == SessionKind::Music {
            strings::audio_window_title(&self.title, info.artist.as_deref())
        } else {
            self.title.clone()
        };
        let exe = std::env::current_exe()
            .inspect_err(|e| log::warn!("cast: cannot find the program folder: {e}"))
            .ok()?;
        let ffmpeg = exe.with_file_name("ffmpeg.exe");
        if !ffmpeg.is_file() {
            log::warn!("cast: {} is missing", ffmpeg.display());
        }
        let (owner, tv) = (self.hwnd.0 as isize, device.ip);
        let st = self.cast_state();
        Some(Request {
            device,
            path: PathBuf::from(&info.path),
            title,
            player: self.engine.player().map(|p| p as Arc<dyn LocalPlayer>),
            ffmpeg: ffmpeg.is_file().then_some(ffmpeg),
            prefs: self.cast_prefs(),
            local: Local {
                position: st.position,
                duration: st.duration,
                // The state holds the user's volume, never the faded output.
                volume: st.volume,
                paused: st.paused,
            },
            lan: Arc::clone(&self.remote.lan),
            preflight: Some(Box::new(move |cancel| {
                let local = local_ip_towards(tv).ok();
                firewall_access(owner, &exe, local, cancel, LanUse::Cast)
            })),
        })
    }

    pub(super) fn start_cast(&mut self, device_id: u64) {
        if self.cast_active() || !self.has_media || self.shutting_down {
            return;
        }
        if self.leave_editor_for(move |app| app.start_cast(device_id)) {
            return;
        }
        let Some(outcome) = self
            .cast_request(device_id)
            .and_then(|request| self.cast.mode.start(request))
        else {
            return;
        };
        // The cast really starts: whoever casts is awake, and a fade gives the volume back.
        self.series_cast_started();
        // Casting and the speech work compete for the same disk, ffmpeg and graphics card: whatever generates
        // or translates subtitles stops (with its servers), and does not come back by itself.
        self.speech_tell(crate::speech::Input::StopAll);
        self.cancel_subtitle_sync(false);
        self.cast.sleep = Some(SleepGuard::new(Hold::System));
        self.convert_playing();
        // SAFETY: plain timer call on our own window.
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_CAST_TICK, TICK_MS, None);
        }
        self.carry_out(outcome);
        self.show_controls();
        self.sync_bar();
    }

    // ------------------------------------------------------------------ while casting

    pub(crate) fn on_cast_event(&mut self, event: CastEvent) {
        match event {
            CastEvent::Devices(found, known) => {
                if self.settings.cast_known_tvs != known {
                    self.settings.cast_known_tvs = known;
                    self.save_settings();
                }
                self.cast.mode.tvs.found(found);
                self.sync_bar();
            }
            CastEvent::Session { id, report } => {
                let outcome = self.cast.mode.report(id, report, self.loading);
                self.carry_out(outcome);
            }
        }
    }

    pub fn on_cast_tick(&mut self) {
        if !self.cast_active() {
            // SAFETY: plain timer call on our own window.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_CAST_TICK);
            }
            return;
        }
        let outcome = self.cast.mode.tick(self.loading);
        self.carry_out(outcome);
        self.flush();
    }

    /// Hands a command of the user to the cast mode. True when it changed what the window shows.
    fn cast_input(&mut self, input: Input) -> bool {
        let outcome = self.cast.mode.input(input);
        self.carry_out(outcome)
    }

    /// Does what the cast mode asks of the player here and of the screen.
    fn carry_out(&mut self, outcome: Outcome) -> bool {
        for action in outcome.here {
            match action {
                // The picture stays where it is while the TV plays; the file is not unloaded.
                Here::Pause => self.engine.run("pause for casting", |p| p.set_paused(true)),
                Here::Show(message) => match message {
                    Message::Notice(Notice::AcceptHint) => {
                        self.osd_for(message_osd(message), theme::OSD_HOLD_LONG)
                    }
                    _ => self.osd(message_osd(message)),
                },
                Here::Left(left) => self.cast_left(left),
                Here::PlayNewFile => self
                    .engine
                    .run("play after casting", |p| p.set_paused(false)),
            }
        }
        if outcome.changed {
            self.sync_bar();
        }
        // The line of the transcript follows the TV.
        self.transcript_position();
        outcome.changed
    }

    // ------------------------------------------------------------------ ending

    /// The cast mode is over: the player goes on as told.
    fn cast_left(&mut self, left: Left) {
        // SAFETY: plain timer call on our own window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_CAST_TICK);
            let _ = KillTimer(Some(self.hwnd), TIMER_CAST_RECAST);
        }
        // This gives the PC back its permission to sleep.
        self.cast.sleep = None;
        self.convert_playing();
        // The file is at the position of the TV already.
        let paused = left.resume.paused();
        self.engine
            .run("resume after casting", move |p| p.set_paused(paused));
        if left.message == Some(Message::Ended) && self.cast_goes_on() {
            return;
        }
        if let Some(message) = left.message {
            let notice = message_osd(message);
            let hold = notice.severity().hold().max(theme::OSD_HOLD_LONG);
            self.osd_for(notice, hold);
        }
        // Automatic translation looks at a new file when it has loaded.
        if !matches!(left.resume, Resume::NewFile { .. }) {
            self.speech_surroundings_changed();
        }
    }

    /// The file ended on the TV and another one of its selection follows there: it is on its way, and
    /// `cast_next_loaded` casts it.
    pub(crate) fn cast_goes_on(&mut self) -> bool {
        if !self.series_tv_ended() || !self.cast.mode.next_file_follows() {
            return false;
        }
        log::info!("cast: the file ended, the next one follows");
        self.step_file(true, false);
        true
    }

    /// The file that has just loaded goes to the TV when it follows the one that ended there.
    pub(crate) fn cast_next_loaded(&mut self) {
        if let Some(tv) = self.cast.mode.tv_for_next() {
            self.start_cast(tv);
            self.cast.mode.next_file_done();
        }
    }

    /// The user asks to stop: playback resumes here from where the TV was, once it is silent.
    pub(super) fn stop_cast(&mut self) {
        self.cast_input(Input::Stop);
    }

    /// A file finished loading: if it is not the one being cast, the cast is over.
    pub(crate) fn cast_file_loaded(&mut self, path: &str) {
        let outcome = self.cast.mode.file_loaded(Path::new(path));
        self.carry_out(outcome);
    }

    /// Closing the application: the TV is stopped before the process goes, within a few seconds.
    pub(crate) fn cast_shutdown(&mut self) {
        self.cast.mode.quit();
        self.cast.mode.stops().wait(STOP_WAIT);
    }

    // ------------------------------------------------------------------ commands

    /// The transport commands of the window act on the TV while casting. True when handled here.
    pub(crate) fn cast_command(&mut self, cmd: &Command) -> bool {
        if !self.cast_active() {
            return false;
        }
        match *cmd {
            Command::TogglePause => {
                self.cast_input(Input::TogglePause);
            }
            Command::SeekSecs(s) => self.cast_seek_relative(s),
            Command::SeekStep(d) => {
                self.cast_seek_relative(f64::from(d) * f64::from(self.settings.seek_step_secs))
            }
            Command::FrameOrMinute(d) => self.cast_seek_relative(f64::from(d) * 60.0),
            Command::VolumeStep(d) => {
                let current = self.cast.mode.view().map_or(0.0, |v| v.volume);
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
        let input = match key {
            MediaKey::Play => Input::Play,
            MediaKey::Pause => Input::Pause,
            MediaKey::Stop => Input::Stop,
            MediaKey::Seek(secs) => {
                self.cast_seek_to(secs);
                return true;
            }
            MediaKey::Next | MediaKey::Previous => return false,
        };
        self.cast_input(input);
        true
    }

    fn cast_seek_relative(&mut self, secs: f64) {
        if self.commands_work() {
            self.cast_input(Input::SeekBy(secs));
            self.osd(Osd::SeekOffset(secs));
        }
    }

    /// Asks the TV to jump to `secs` and shows it at once.
    pub(crate) fn cast_seek_to(&mut self, secs: f64) {
        self.scrub = None;
        self.cast_input(Input::SeekTo(secs));
        self.sync_bar();
    }

    /// Volume of the TV, 0 to 100.
    pub(crate) fn cast_set_volume(&mut self, v: f64) {
        self.cast_input(Input::SetVolume(v));
        // Also when nothing changed: a slider that was moved goes back.
        self.sync_bar();
        if self.commands_work()
            && let Some(view) = self.cast.mode.view()
        {
            self.osd(Osd::Volume(view.volume));
        }
    }

    fn cast_toggle_mute(&mut self) {
        if self.commands_work() {
            self.cast_input(Input::ToggleMute);
            let muted = self.cast.mode.view().is_some_and(|v| v.muted);
            self.osd(if muted { Key::Muted } else { Key::Unmuted });
        }
    }

    /// The audio or subtitle track changed: the TV plays the file again from where it is, with the new choice.
    pub(crate) fn cast_tracks_changed(&mut self) {
        if !self.cast_active() {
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
        let prefs = self.cast_prefs();
        let outcome = self.cast.mode.tracks_changed(prefs);
        self.carry_out(outcome);
    }
}
