//! Series playback on the Windows side: the skip button, the next-episode button, the sleep timer and the
//! intro found by sound. The rules and the order they act in are the core's `SeriesSession`; this folder
//! tells it what happens (with the facts of the moment), keeps the clock, draws the buttons and carries
//! out the effects it returns.

mod effects;
pub(crate) mod prompts;
mod sleep;

pub(crate) use lanterna_core::media::file_end::FileEnd;
pub(crate) use lanterna_core::media::skip::SkipShown;

use crate::app::{App, TIMER_SERIES};
use crate::input::Mods;
use crate::menus::menu::{IntroMenu, SleepMenu};
use crate::panels::settings::preferences::AbLoop;
use crate::platform::power::{Power, SystemPower};
use crate::platform::sleep_guard::{Hold, SleepGuard};
use crate::video::engine::CoreEvent;
use lanterna_core::MediaProfile;
use lanterna_core::media::intro::session::{DiskScanner, IntroReport, IntroSession};
use lanterna_core::media::prompts::{NextKey, PromptKeyAction, next_prompt_key};
use lanterna_core::media::series_session::{
    Effect, Facts, IntroFile, OpenFile, SeriesSession, TICK_MS, intro_file,
};
use lanterna_core::media::sleep::{SleepAction, SleepSetting};
use sleep::PowerDialog;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

pub(crate) struct SeriesState {
    pub session: SeriesSession<Instant>,
    power: Box<dyn Power>,
    /// The question before suspend or shutdown, while it is on screen.
    dialog: Option<PowerDialog>,
    /// Held while a suspend or shutdown is on its way.
    awake: Option<SleepGuard>,
    intro_attached: bool,
    ticking: bool,
}

impl SeriesState {
    pub(crate) fn new() -> Self {
        Self {
            session: SeriesSession::default(),
            power: Box::new(SystemPower),
            dialog: None,
            awake: None,
            intro_attached: false,
            ticking: false,
        }
    }
}

impl App {
    /// The clock of the session, in milliseconds.
    pub(crate) fn series_now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    /// What the session needs to know now.
    fn series_facts(&self) -> Facts {
        Facts {
            now_ms: self.series_now_ms(),
            position: self.st.position,
            paused: self.st.paused,
            eof_reached: self.st.eof_reached,
            passthrough: self.passthrough_active(),
            has_media: self.has_media,
            loading: self.loading || self.stepping,
            series_profile: self.profile.series,
            pip: self.win.is_pip(),
            casting: self.cast_active(),
            overlay_open: self.overlay_open(),
            question_open: self.speech_asks(),
            is_last: self.is_last_file(),
            can_step: self.can_step_file(true),
            selection: self.plays_selection(),
            repeat: self.repeat,
            ab_loop: self.ab_loop != AbLoop::Off,
            skip_mode: self.settings.skip_intro,
            auto_next: self.settings.auto_next_episode,
            sleep_action: self.settings.sleep_action,
            can_suspend: true,
            can_shutdown: true,
            converting: self.convert.busy(),
        }
    }

    /// An idle computer must not sleep while a suspend or shutdown is on its way: the question would be
    /// found past its time, and the shutdown that waits would never happen.
    fn series_hold_awake(&mut self) {
        if self.series.session.power_pending() {
            self.series
                .awake
                .get_or_insert_with(|| SleepGuard::new(Hold::System));
        } else {
            self.series.awake = None;
        }
    }

    /// Calls the session with the facts of the moment, then runs what it returns and starts the clock
    /// when it has work.
    fn series_call(
        &mut self,
        call: impl FnOnce(&mut SeriesSession<Instant>, &Facts) -> Vec<Effect<Instant>>,
    ) {
        let facts = self.series_facts();
        let effects = call(&mut self.series.session, &facts);
        self.run_effects(effects);
        self.series_ensure_timer();
    }

    fn plays_selection(&self) -> bool {
        self.engine.player().is_some_and(|p| p.plays_selection())
    }

    /// Whether the current file is the last one a step forward can reach.
    fn is_last_file(&self) -> bool {
        !lanterna_core::library::playlist::can_step(self.folder, true, lanterna_core::Repeat::Off)
    }

    /// The row text of the next file when it is the following episode of the current one.
    fn following_episode(&self) -> Option<String> {
        if self
            .info
            .as_ref()
            .is_none_or(|i| !MediaProfile::for_info(i).series)
        {
            return None;
        }
        let list = self.engine.player()?.playlist()?;
        let next = list.items().get(list.index() + 1)?;
        let current = list.current()?;
        if !lanterna_core::library::series::follows(current, next) {
            return None;
        }
        lanterna_core::library::series::playlist_label(next)
    }

    /// Whether any modal overlay panel (gear, settings, about, shortcuts, playlist, etc.) is open
    /// or still fading out.
    pub(crate) fn overlay_open(&self) -> bool {
        self.settings_open || self.ui.as_ref().is_some_and(crate::draw::Ui::settings_open)
    }

    // ---------------------------------------------------------------------------------- the clock

    /// Starts the clock when the session has work for it.
    pub(crate) fn series_ensure_timer(&mut self) {
        if self.series.ticking || !self.series.session.needs_clock(&self.series_facts()) {
            return;
        }
        // SAFETY: plain timer call on our own window.
        let started = unsafe { SetTimer(Some(self.hwnd), TIMER_SERIES, TICK_MS as u32, None) } != 0;
        self.series.ticking = started;
    }

    pub fn on_series_timer(&mut self) {
        let facts = self.series_facts();
        let effects = self.series.session.tick(&facts);
        self.run_effects(effects);
        if !self.series.session.needs_clock(&self.series_facts()) {
            // SAFETY: plain timer call on our own window.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_SERIES);
            }
            self.series.ticking = false;
        }
        self.refresh_gear_if_changed();
        self.flush();
    }

    // ------------------------------------------------------------------- what happens to the file

    /// A new file is open.
    pub(crate) fn series_loaded(&mut self) {
        self.attach_intro();
        let following = self.following_episode();
        let intro = self.intro_now();
        let facts = self.series_facts();
        let Some(info) = self.info.as_ref() else {
            return;
        };
        let file = OpenFile {
            load: info.loaded_at,
            path: Path::new(&info.path),
            series: self.profile.series,
            duration: info.duration,
            chapters: &info.chapters,
            intro: intro.as_ref(),
        };
        let effects = self.series.session.loaded(file, following, &facts);
        self.run_effects(effects);
        self.series_ensure_timer();
    }

    /// The same recording now plays as its low-resolution preview.
    pub(crate) fn series_preview_loaded(&mut self, load: Instant) {
        self.series.session.preview_loaded(load);
    }

    /// The file failed or nothing is open any more.
    pub(crate) fn series_closed(&mut self) {
        self.series_call(|s, _| s.closed());
    }

    /// Another file was asked for, or the request was refused.
    pub(crate) fn series_file_requested(&mut self) {
        self.series_call(|s, _| s.file_requested());
    }

    pub(crate) fn series_cast_started(&mut self) {
        self.series_call(|s, _| s.cast_started());
    }

    /// The playlist changed (a file opened, shuffle, repeat, rows added, removed or moved).
    pub(crate) fn series_playlist_changed(&mut self) {
        let following = self.following_episode();
        self.series_call(|s, f| s.playlist_changed(following, f));
    }

    /// A setting the buttons depend on changed: skip mode, automatic next episode, repeat, A-B loop; or
    /// a panel closed.
    pub(crate) fn series_settings_changed(&mut self) {
        self.series_call(|s, f| s.settings_changed(f));
    }

    /// Playback was paused or resumed, or reached or left its end.
    pub(crate) fn series_state_changed(&mut self) {
        self.series_call(|s, f| s.state_changed(f));
    }

    /// A panel opens over the buttons.
    pub(crate) fn series_prompts_covered(&mut self) {
        self.series_call(|s, f| s.prompts_covered(f));
    }

    /// The open file reached its end here: what that means for the playlist.
    pub(crate) fn series_file_ended(&mut self) -> FileEnd {
        let following = self.following_episode();
        let facts = self.series_facts();
        let (end, effects) = self.series.session.file_ended(following, &facts);
        self.run_effects(effects);
        self.series_ensure_timer();
        end
    }

    /// The file being cast reached its end on the TV: whether the next one goes there now.
    pub(crate) fn series_tv_ended(&mut self) -> bool {
        let facts = self.series_facts();
        let advances = self.series.session.tv_ended(&facts);
        self.series_ensure_timer();
        advances
    }

    // --------------------------------------------------------------------------------- the buttons

    /// The skip key, or a click on the button.
    pub(crate) fn skip_now(&mut self) {
        self.series_call(|s, f| s.skip_now(f));
    }

    /// The next-episode button, or Enter.
    pub(crate) fn next_play_now(&mut self) {
        let following = self.following_episode();
        self.series_call(|s, f| s.next_play_now(following, f));
    }

    fn next_cancel(&mut self) {
        self.series_call(|s, f| s.next_cancel(f));
    }

    /// Escape cancels the visible countdown, including with focus or in fullscreen.
    /// Enter plays immediately when no other control has focus.
    pub(crate) fn next_prompt_key(&mut self, vk: u16, mods: Mods, repeat: bool) -> bool {
        use crate::draw::widgets::WidgetId;
        let active = !self.settings_open
            && !self.menu_open
            && self.is_widget_activatable(WidgetId::NextPlay);
        let key = if vk == VK_ESCAPE.0 {
            Some(NextKey::Escape)
        } else if vk == VK_RETURN.0 {
            Some(NextKey::Enter)
        } else {
            None
        };
        let modified = mods.primary || mods.alt || mods.shift;
        match next_prompt_key(key, modified, repeat, self.focus.is_some(), active) {
            Some(PromptKeyAction::Cancel) => {
                self.next_cancel();
                true
            }
            Some(PromptKeyAction::PlayNow) => {
                self.next_play_now();
                true
            }
            None => false,
        }
    }

    // ----------------------------------------------------------------------------------- the timer

    pub(crate) fn sleep_menu_state(&self) -> SleepMenu {
        SleepMenu {
            setting: self.series.session.sleep_setting(),
            minutes_left: self.series.session.sleep_minutes_left(self.series_now_ms()),
            action: self.settings.sleep_action,
            can_suspend: true,
            can_shutdown: true,
        }
    }

    pub(crate) fn set_sleep_timer(&mut self, setting: SleepSetting) {
        self.series_call(|s, f| s.set_sleep(setting, f));
    }

    pub(crate) fn cycle_sleep_timer(&mut self) {
        self.series_call(|s, f| s.cycle_sleep(f));
    }

    pub(crate) fn set_sleep_action(&mut self, action: SleepAction) {
        if self.settings.sleep_action != action {
            self.settings.sleep_action = action;
            self.commit_settings(false);
        }
    }

    // --------------------------------------------------------------------------------- the intro

    /// Gives the session what searches and keeps the intro marks, once.
    fn attach_intro(&mut self) {
        if self.series.intro_attached {
            return;
        }
        let dir = self.speech.dirs().data.join("intro");
        let scanner = DiskScanner::new(dir, crate::speech::procs::bundled_ffmpeg);
        let events = Arc::clone(&self.events);
        let session = IntroSession::new(
            Arc::new(scanner),
            Arc::new(move |report| events.push(CoreEvent::Intro(report))),
        );
        self.series.session.attach_intro(session);
        self.series.intro_attached = true;
    }

    /// The open file as the intro search needs it. The audio track counts only once the player's state is
    /// about this file.
    fn intro_now(&self) -> Option<IntroFile> {
        let mut file = intro_file(self.info.as_ref()?, self.st.audio_track)?;
        if self.st.path.as_deref().map(Path::new) != Some(file.path.as_path()) {
            file.audio = None;
        }
        Some(file)
    }

    /// The playback state or the tracks changed.
    pub(crate) fn series_intro_changed(&mut self) {
        if !self.series.session.intro_wanted() {
            return;
        }
        let file = self.intro_now();
        let facts = self.series_facts();
        self.series
            .session
            .intro_state_changed(file.as_ref(), &facts);
        self.series_ensure_timer();
    }

    pub(crate) fn intro_menu_state(&self) -> IntroMenu {
        let file = self.intro_now();
        self.series
            .session
            .intro_menu(file.as_ref(), &self.series_facts())
    }

    /// Shift+X: the first press marks where the intro starts, the second where it ends.
    pub(crate) fn mark_intro(&mut self) {
        let (file, position) = (self.intro_now(), self.watched_position());
        self.series_call(|s, f| s.mark_intro(file.as_ref(), position, f));
    }

    pub(crate) fn mark_intro_start(&mut self) {
        let (file, position) = (self.intro_now(), self.watched_position());
        self.series_call(|s, f| s.mark_intro_start(file.as_ref(), position, f));
    }

    pub(crate) fn mark_intro_end(&mut self) {
        let (file, position) = (self.intro_now(), self.watched_position());
        self.series_call(|s, f| s.mark_intro_end(file.as_ref(), position, f));
    }

    /// Forgets the mark of the series, the answers kept for it and the intro offered now.
    pub(crate) fn clear_intro(&mut self) {
        let file = self.intro_now();
        self.series_call(|s, f| s.clear_intro(file.as_ref(), f));
    }

    pub(crate) fn on_intro_event(&mut self, report: IntroReport) {
        let file = self.intro_now();
        self.series_call(|s, f| s.intro_reported(report, file.as_ref(), f));
    }
}

#[cfg(test)]
mod tests;
