//! The next-episode countdown and its play and cancel actions.

use std::rc::Rc;

use adw::prelude::*;
use std::time::Duration;

use lanterna_core::Repeat;
use lanterna_core::media::file_end::{
    FileEnd, FileEndFacts, HeldEnd, HeldEndPlan, decide_file_end, decide_tv_end, held_end_plan,
    overlay_holds_next,
};
use lanterna_core::media::next_episode::NextView;
use lanterna_core::media::prompts::{
    NextKey, PromptKeyAction, autoplay_eligible, autoplay_settings_enabled, next_prompt_key,
};

use super::prompts::{CountdownClock, Prompt};
use crate::app::state::Inner;
use crate::controls::layout::WidgetId;
use crate::controls::model::AbLoop;
use crate::i18n::{self, Key as Text};
use crate::input::{Key, Mods};
use crate::theme;

impl Inner {
    pub(crate) fn next_autoplay_settings_enabled(&self) -> bool {
        autoplay_settings_enabled(
            self.controller.settings().auto_next_episode,
            self.series.borrow().sleep.setting(),
            self.controller.repeat() == Repeat::File,
            self.s.borrow().ab_loop != AbLoop::Off,
        )
    }

    pub(crate) fn next_autoplay_eligible(&self) -> bool {
        let enabled = self.next_autoplay_settings_enabled();
        let sr = self.series.borrow();
        autoplay_eligible(
            enabled,
            sr.next.has_trigger(),
            sr.next.is_candidate(),
            sr.next.is_cancelled(),
        )
    }

    /// Returns true when the countdown advanced playback to the next file.
    pub(crate) fn tick_next(self: &Rc<Self>, now: u64) -> bool {
        let enabled = self.next_autoplay_settings_enabled();
        let st = self.controller.state();
        let view = {
            let mut sr = self.series.borrow_mut();
            sr.next.set_enabled(enabled);
            sr.next.update(st.position, st.paused, now)
        };
        match view {
            NextView::Hidden => {
                self.series.borrow_mut().next_counting = false;
                self.show_next(None, now);
            }
            NextView::Counting { remaining_ms } => {
                self.series.borrow_mut().next_counting = true;
                self.show_next(Some(remaining_ms), now);
            }
            NextView::PlayNow => {
                log::info!("next episode: countdown ended, playing");
                self.series.borrow_mut().next_counting = false;
                self.show_next(None, now);
                self.play_following_episode();
                return true;
            }
        }
        false
    }

    /// Starts the next file, but only if the file this was decided for is still the open one.
    pub(crate) fn play_following_episode(&self) {
        let loaded_at = {
            let mut sr = self.series.borrow_mut();
            sr.next_started = true;
            sr.loaded_at
        };
        if let Some(loaded_at) = loaded_at {
            self.controller.next_in_folder_playing_after(loaded_at);
        }
    }

    pub(super) fn show_next(self: &Rc<Self>, remaining_ms: Option<u64>, now_ms: u64) {
        let running = !self.controller.state().paused && !self.s.borrow().panel_open;
        let captured_at = self.s.borrow().epoch + Duration::from_millis(now_ms);
        let (was_shown, prompt) = {
            let mut sr = self.series.borrow_mut();
            let prompt = remaining_ms
                .zip(sr.next_label.as_deref())
                .map(|(remaining, episode)| {
                    Prompt::next(
                        i18n::text(Text::NextEpisodeButton),
                        i18n::text_with(Text::NextEpisodeTitle, &[("episode", episode)]),
                        CountdownClock::new(remaining, captured_at, running),
                    )
                });
            let was_shown = std::mem::replace(&mut sr.next_shown, prompt.is_some());
            (was_shown, prompt)
        };
        if !was_shown && prompt.is_none() {
            return;
        }
        if !was_shown && let Some(description) = prompt.as_ref().and_then(|p| p.description.clone())
        {
            log::info!("next episode: button shown");
            self.layer
                .announce(&description, gtk::AccessibleAnnouncementPriority::Medium);
        }
        let animating = prompt
            .as_ref()
            .and_then(|p| p.countdown)
            .is_some_and(|c| c.animating(std::time::Instant::now()));
        self.set_prompt(WidgetId::NextPlay, prompt);
        if animating {
            self.arm_countdown_anim();
        }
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

    pub(crate) fn next_play_now(self: &Rc<Self>) {
        let now = self.series_now_ms();
        let following = self.following_episode();
        let enabled = self.next_autoplay_settings_enabled();
        {
            let mut sr = self.series.borrow_mut();
            sr.next.set_candidate(following.is_some());
            sr.next_label = following;
            sr.next.set_enabled(enabled);
        }
        if self.series.borrow().next_label.is_none() || !enabled || !self.series_prompts_allowed() {
            self.series.borrow_mut().next_counting = false;
            self.show_next(None, now);
            return;
        }
        let ready = self.series.borrow_mut().next.play_now();
        if ready {
            log::info!("next episode: playing now");
            self.series.borrow_mut().next_counting = false;
            self.show_next(None, now);
            self.play_following_episode();
        }
    }

    /// Cancel: the file plays to its end and playback stops there.
    fn next_cancel(self: &Rc<Self>) {
        let now = self.series_now_ms();
        log::info!("next episode: cancelled");
        {
            let mut sr = self.series.borrow_mut();
            sr.next.cancel();
            sr.next_counting = false;
        }
        self.show_next(None, now);
        self.tick_skip(now);
        self.osd(
            || i18n::text(Text::NextEpisodeCancelled).to_owned(),
            theme::OSD_HOLD,
        );
    }

    /// A file reached its end: what the playlist should do.
    pub(crate) fn series_file_ended(self: &Rc<Self>) -> FileEnd {
        let held = self.series.borrow_mut().held_end.take();
        let is_last = self.is_last_file();
        let sleep_fired = self.series.borrow_mut().sleep.file_ended(is_last);
        if sleep_fired {
            self.sleep_fire();
            return FileEnd::Stop;
        }
        let following = self.following_episode();
        let enabled = self.next_autoplay_settings_enabled();
        {
            let mut sr = self.series.borrow_mut();
            sr.next.set_candidate(following.is_some());
            sr.next_label = following;
            sr.next.set_enabled(enabled);
        }
        let selection = self.plays_selection();
        let next_due = self.series.borrow().next_counting || self.next_autoplay_eligible();
        let overlay_held = overlay_holds_next(self.s.borrow().panel_open, next_due, selection);
        if overlay_held {
            log::info!("next episode: file ended while overlay open, stopping");
            {
                let mut sr = self.series.borrow_mut();
                sr.next.cancel();
                sr.next_counting = false;
            }
            self.show_next(None, self.series_now_ms());
            return FileEnd::Stop;
        }
        let (finished, cancelled, plays_through) = {
            let mut sr = self.series.borrow_mut();
            (
                sr.next.file_ended(),
                sr.next.is_cancelled(),
                sr.sleep.plays_through(),
            )
        };
        let (has_trigger, candidate, started) = {
            let sr = self.series.borrow();
            (
                sr.next.has_trigger(),
                sr.next.is_candidate(),
                sr.next_started,
            )
        };
        let sleep_held = self.series.borrow().sleep_hold.is_held();
        let decision = decide_file_end(FileEndFacts {
            sleep_stopped: sleep_held,
            overlay_held: false,
            next_finished_at_end: finished,
            next_cancelled: cancelled,
            sleep_plays_through: plays_through,
            is_last,
            in_pip: crate::pip::is_pip(),
            autoplay_eligible: autoplay_eligible(enabled, has_trigger, candidate, cancelled),
            next_started: started,
            selection,
            repeat: self.controller.repeat(),
            can_step: self.can_step_file(true),
            question_open: self.speech_asks(),
            held: held.is_some(),
        });
        if finished {
            self.series.borrow_mut().next_counting = false;
            self.show_next(None, self.series_now_ms());
        }
        if decision == FileEnd::Advanced {
            log::info!("file ended, playing the next one (selection: {selection})");
            // The loop belongs to the file that ended; the next one is on its way.
            self.clear_ab_loop();
            self.begin_loading();
            self.play_following_episode();
        } else if decision == FileEnd::Wait {
            self.hold_end(HeldEnd::Here);
        }
        decision
    }

    /// The next file waits for the answer to an open question; the clock looks for it.
    fn hold_end(self: &Rc<Self>, end: HeldEnd) {
        log::info!("file ended under a question: the next one waits");
        self.series.borrow_mut().held_end = Some(end);
        self.series_ensure_timer();
    }

    /// One beat for an end that waits for an answer.
    pub(super) fn decide_held_end(self: &Rc<Self>) {
        let held = self.series.borrow().held_end;
        let Some(held) = held else {
            return;
        };
        let st = self.controller.state();
        let at_end = st.eof_reached && self.s.borrow().wanted && self.s.borrow().loading == 0;
        let casting = self.cast_active();
        match held_end_plan(held, self.speech_asks(), at_end, st.paused, casting) {
            HeldEndPlan::Keep => {}
            HeldEndPlan::Forget => self.series.borrow_mut().held_end = None,
            HeldEndPlan::Decide if held == HeldEnd::Here => {
                self.series_file_ended();
            }
            HeldEndPlan::Decide => {
                self.cast_goes_on();
            }
        }
    }

    fn plays_selection(&self) -> bool {
        self.controller
            .player()
            .is_some_and(|p| p.plays_selection())
    }

    /// The file being cast reached its end on the TV: whether the next one goes there now.
    pub(crate) fn series_tv_ended(self: &Rc<Self>) -> bool {
        let held = self.series.borrow_mut().held_end.take();
        let is_last = self.is_last_file();
        let (sleep_stopped, next_cancelled) = {
            let sr = self.series.borrow();
            let sleep = sr.sleep_hold.is_held() || sr.sleep.waits_for_end(is_last);
            (sleep, sr.next.is_cancelled())
        };
        let decision = decide_tv_end(FileEndFacts {
            sleep_stopped,
            next_cancelled,
            is_last,
            selection: self.plays_selection(),
            repeat: self.controller.repeat(),
            can_step: self.can_step_file(true),
            question_open: self.speech_asks(),
            held: held.is_some(),
            ..FileEndFacts::default()
        });
        if decision == FileEnd::Wait {
            self.hold_end(HeldEnd::OnTv);
        }
        decision == FileEnd::Advanced
    }
}
