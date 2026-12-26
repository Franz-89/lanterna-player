//! Series playback on the Linux side: the skip button, the next-episode button and the sleep
//! timer. The rules and the state are the core's `SeriesSession`; this folder tells it what
//! happens (with the facts of the moment), runs the effects it returns (`effects`), draws the two
//! buttons (`prompts`), keeps the question before the computer goes down (`power`) and the search
//! for the intro (`intro`).

mod effects;
pub(crate) mod intro;
mod power;
pub(crate) mod prompts;

pub(crate) use lanterna_core::media::file_end::FileEnd;

use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;
use lanterna_core::MediaInfo;
use lanterna_core::MediaProfile;
use lanterna_core::media::prompts::{NextKey, PromptKeyAction, next_prompt_key};
use lanterna_core::media::series_session::{Effect, Facts, OpenFile, SeriesSession, TICK_MS};

use crate::app::state::Inner;
use crate::cast::SleepGuard;
use crate::controls::layout::WidgetId;
use crate::controls::model::AbLoop;
use crate::input::{Key, Mods, text_of};
use crate::platform::power::{Power, SystemPower};

pub(crate) struct Series {
    /// Everything the series features know: the buttons, the countdown, the sleep timer, the intro.
    pub(crate) session: SeriesSession<Instant>,
    power: Rc<dyn Power>,
    /// The question before suspend or shutdown, while it is open.
    dialog: Option<power::PowerDialog>,
    /// Held while a suspend or shutdown is on its way.
    awake: Option<SleepGuard>,
    /// The clock, while something needs it.
    timer: Option<glib::SourceId>,
    /// The countdown fill is being redrawn every frame.
    animating: bool,
    /// Whole minutes left of the timer as the gear last showed them.
    shown_minutes: Option<u32>,
}

impl Series {
    pub(crate) fn new() -> Self {
        Self {
            session: SeriesSession::default(),
            power: Rc::new(SystemPower::default()),
            dialog: None,
            awake: None,
            timer: None,
            animating: false,
            shown_minutes: None,
        }
    }
}

impl Default for Series {
    fn default() -> Self {
        Self::new()
    }
}

impl Inner {
    /// The clock of this feature, in milliseconds.
    pub(crate) fn series_now_ms(&self) -> u64 {
        self.s.borrow().epoch.elapsed().as_millis() as u64
    }

    /// What the app knows now, for every call into the session.
    fn series_facts(&self) -> Facts {
        let st = self.controller.state();
        let settings = self.controller.settings();
        let power = Rc::clone(&self.series.borrow().power);
        let casting = self.cast_active();
        let question_open = self.speech_asks();
        let is_last = self.is_last_file();
        let can_step = self.can_step_file(true);
        let selection = self.plays_selection();
        let converting = self.convert.borrow().busy();
        let s = self.s.borrow();
        Facts {
            now_ms: s.epoch.elapsed().as_millis() as u64,
            position: st.position,
            paused: st.paused,
            eof_reached: st.eof_reached,
            passthrough: st.audio_passthrough,
            has_media: s.wanted,
            loading: s.loading != 0,
            series_profile: s.profile.series,
            pip: crate::pip::is_pip(),
            casting,
            overlay_open: s.panel_open,
            question_open,
            is_last,
            can_step,
            selection,
            repeat: self.controller.repeat(),
            ab_loop: s.ab_loop != AbLoop::Off,
            skip_mode: settings.skip_intro,
            auto_next: settings.auto_next_episode,
            sleep_action: settings.sleep_action,
            can_suspend: power.can_suspend(),
            can_shutdown: power.can_shutdown(),
            converting,
        }
    }

    /// An idle computer must not sleep while a suspend or shutdown is on its way: the question would be
    /// found past its time, and the shutdown that waits would never happen.
    fn series_hold_awake(&self) {
        let mut sr = self.series.borrow_mut();
        if !sr.session.power_pending() {
            sr.awake = None;
        } else if sr.awake.is_none() {
            sr.awake = Some(SleepGuard::new(
                self.window.application(),
                Some(self.window.upcast_ref::<gtk::Window>()),
                text_of("menu_sleep_timer"),
            ));
        }
    }

    /// Calls the session with the facts of the moment, runs the effects it returns once it is no
    /// longer borrowed (an effect may call back), and starts the clock when it has work.
    pub(crate) fn series_call(
        self: &Rc<Self>,
        call: impl FnOnce(&mut SeriesSession<Instant>, &Facts) -> Vec<Effect<Instant>>,
    ) {
        let facts = self.series_facts();
        let effects = call(&mut self.series.borrow_mut().session, &facts);
        self.run_effects(effects);
        self.series_ensure_clock();
    }

    /// A new file is open.
    pub(crate) fn series_loaded(self: &Rc<Self>, info: &MediaInfo) {
        let series = MediaProfile::for_info(info).series;
        let following = series.then(|| self.following_in_playlist()).flatten();
        let intro = self.intro_file_of(info);
        self.series_call(|s, f| {
            let file = OpenFile {
                load: info.loaded_at,
                path: Path::new(&info.path),
                series,
                duration: info.duration,
                chapters: &info.chapters,
                intro: intro.as_ref(),
            };
            s.loaded(file, following, f)
        });
    }

    /// The file went away (a failure, or nothing is open): no prompt, no chapters.
    pub(crate) fn series_closed(self: &Rc<Self>) {
        self.series_call(|s, _| s.closed());
    }

    /// The open Insta360 file reloaded as its preview: the same file under a new load.
    pub(crate) fn series_preview_loaded(&self, info: &MediaInfo) {
        self.series
            .borrow_mut()
            .session
            .preview_loaded(info.loaded_at);
    }

    /// Another file was asked for, or a request for one was refused.
    pub(crate) fn series_file_requested(self: &Rc<Self>) {
        self.series_call(|s, _| s.file_requested());
    }

    /// A TV plays now.
    pub(crate) fn series_cast_started(self: &Rc<Self>) {
        self.series_call(|s, _| s.cast_started());
    }

    /// The playlist changed (shuffle, rows added, removed or moved): is the next file still the
    /// following episode of this one?
    pub(crate) fn series_playlist_changed(self: &Rc<Self>) {
        let following = self.following_episode();
        self.series_call(|s, f| s.playlist_changed(following, f));
    }

    /// A setting the buttons depend on changed.
    pub(crate) fn series_settings_changed(self: &Rc<Self>) {
        self.series_call(|s, f| s.settings_changed(f));
    }

    /// The player paused or resumed, or reached or left the end of the file.
    pub(crate) fn series_state_changed(self: &Rc<Self>) {
        self.series_call(|s, f| s.state_changed(f));
    }

    /// A panel opened over the buttons.
    pub(crate) fn series_prompts_covered(self: &Rc<Self>) {
        self.series_call(|s, f| s.prompts_covered(f));
    }

    /// A file reached its end: what the playlist should do.
    pub(crate) fn series_file_ended(self: &Rc<Self>) -> FileEnd {
        let following = self.following_episode();
        let mut end = FileEnd::Continue;
        self.series_call(|s, f| {
            let (decided, effects) = s.file_ended(following, f);
            end = decided;
            effects
        });
        end
    }

    /// The file being cast reached its end on the TV: whether the next one goes there now.
    pub(crate) fn series_tv_ended(self: &Rc<Self>) -> bool {
        let facts = self.series_facts();
        let advanced = self.series.borrow_mut().session.tv_ended(&facts);
        self.series_ensure_clock();
        advanced
    }

    /// The skip key, or a click on the button.
    pub(crate) fn skip_now(self: &Rc<Self>) {
        self.series_call(|s, f| s.skip_now(f));
    }

    /// The next-episode button, or Enter.
    pub(crate) fn next_play_now(self: &Rc<Self>) {
        let following = self.following_episode();
        self.series_call(|s, f| s.next_play_now(following, f));
    }

    /// Escape: the file plays to its end and playback stops there.
    fn next_cancel(self: &Rc<Self>) {
        self.series_call(|s, f| s.next_cancel(f));
    }

    /// Escape cancels the visible countdown, including with focus or in full screen. Enter plays
    /// immediately when no other control has focus. True when the key was used.
    pub(crate) fn next_prompt_key(self: &Rc<Self>, key: Key, mods: Mods, repeat: bool) -> bool {
        let (has_focus, active) = {
            let s = self.s.borrow();
            (
                s.focus.is_some(),
                !s.panel_open && !s.popover_open && self.next_prompt_active(),
            )
        };
        let key = match key {
            Key::Escape => Some(NextKey::Escape),
            Key::Enter => Some(NextKey::Enter),
            _ => None,
        };
        let modified = mods.primary || mods.alt || mods.shift;
        match next_prompt_key(key, modified, repeat, has_focus, active) {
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

    /// The next-episode button is on screen and can be pressed.
    fn next_prompt_active(&self) -> bool {
        self.layer.read(|m| m.bar.can_focus(WidgetId::NextPlay))
    }

    /// Whether the current file is the last one a step forward can reach.
    pub(crate) fn is_last_file(&self) -> bool {
        !lanterna_core::library::playlist::can_step(
            self.s.borrow().folder,
            true,
            lanterna_core::Repeat::Off,
        )
    }

    /// Whether the files of the playlist were chosen together.
    pub(crate) fn plays_selection(&self) -> bool {
        self.controller
            .player()
            .is_some_and(|p| p.plays_selection())
    }

    /// The row text of the next file when it is the following episode of the current one.
    pub(crate) fn following_episode(&self) -> Option<String> {
        if !self.s.borrow().profile.series {
            return None;
        }
        self.following_in_playlist()
    }

    fn following_in_playlist(&self) -> Option<String> {
        let list = self.controller.player()?.playlist()?;
        let next = list.items().get(list.index() + 1)?;
        let current = list.current()?;
        if !lanterna_core::library::series::follows(current, next) {
            return None;
        }
        lanterna_core::library::series::playlist_label(next)
    }

    /// Starts the clock when the session has work for it.
    fn series_ensure_clock(self: &Rc<Self>) {
        if self.series.borrow().timer.is_some() {
            return;
        }
        let facts = self.series_facts();
        if !self.series.borrow().session.needs_clock(&facts) {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local(Duration::from_millis(TICK_MS), move || {
            match weak.upgrade() {
                Some(inner) if inner.on_series_timer() => glib::ControlFlow::Continue,
                _ => glib::ControlFlow::Break,
            }
        });
        self.series.borrow_mut().timer = Some(id);
    }

    /// One beat of the clock. Returns whether it keeps running.
    fn on_series_timer(self: &Rc<Self>) -> bool {
        self.series_call(|s, f| s.tick(f));
        let facts = self.series_facts();
        // The gear shows the minutes left: it follows when a minute goes by.
        let minutes = self
            .series
            .borrow()
            .session
            .sleep_minutes_left(facts.now_ms);
        let changed =
            std::mem::replace(&mut self.series.borrow_mut().shown_minutes, minutes) != minutes;
        if changed && self.panel_open() {
            self.refresh_gear();
        }
        if self.series.borrow().session.needs_clock(&facts) {
            return true;
        }
        self.series.borrow_mut().timer = None;
        false
    }

    /// Shows, changes or removes one of the buttons above the bar.
    pub(crate) fn set_prompt(self: &Rc<Self>, id: WidgetId, prompt: Option<prompts::Prompt>) {
        let changed = self.layer.with(|m| m.bar.set_prompt(id, prompt));
        if changed {
            self.layer.queue_draw();
            self.prompt_lost();
        }
    }

    /// A button that had the pointer, the press or the keyboard focus went away.
    fn prompt_lost(self: &Rc<Self>) {
        let gone = |id: Option<WidgetId>| {
            id.is_some_and(|id| {
                matches!(id, WidgetId::Skip | WidgetId::NextPlay)
                    && !self
                        .layer
                        .read(|m| m.bar.widget(id).is_some_and(|w| w.visible))
            })
        };
        let (hot, pressed, focus) = {
            let s = self.s.borrow();
            (s.hot, s.pressed, s.focus)
        };
        if gone(pressed) {
            self.s.borrow_mut().pressed = None;
        }
        if gone(hot) {
            self.set_hot(None);
        }
        if gone(focus) {
            self.focus_clear();
        }
        self.update_tooltip();
    }

    /// Redraws every frame while the countdown fill moves.
    pub(crate) fn arm_countdown_anim(self: &Rc<Self>) {
        if std::mem::replace(&mut self.series.borrow_mut().animating, true) {
            return;
        }
        let layer = self.layer.clone();
        let weak = Rc::downgrade(self);
        self.layer.add_tick_callback(move |_, _| {
            let go = layer.read(|m| m.bar.countdown_animating(Instant::now()));
            layer.queue_draw();
            if go {
                glib::ControlFlow::Continue
            } else {
                if let Some(inner) = weak.upgrade() {
                    inner.series.borrow_mut().animating = false;
                }
                glib::ControlFlow::Break
            }
        });
    }
}

#[cfg(test)]
mod tests;
