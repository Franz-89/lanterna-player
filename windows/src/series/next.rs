//! The next-episode countdown and its play and cancel actions.

use crate::app::App;
use crate::controls::osd::Osd;
use crate::draw::widgets::WidgetId;
use crate::input::Mods;
use crate::panels::settings::preferences::AbLoop;
use crate::series::prompts::{CountdownClock, PromptButton};
use crate::strings::{self, Key};
use lanterna_core::Repeat;
use lanterna_core::media::file_end::{
    FileEnd, FileEndFacts, HeldEnd, HeldEndPlan, decide_file_end, decide_tv_end, held_end_plan,
    overlay_holds_next,
};
use lanterna_core::media::next_episode::NextView;
use lanterna_core::media::prompts::{
    NextKey, PromptKeyAction, autoplay_eligible, autoplay_settings_enabled, next_prompt_key,
};
use std::time::Duration;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};

impl App {
    pub(crate) fn next_autoplay_settings_enabled(&self) -> bool {
        autoplay_settings_enabled(
            self.settings.auto_next_episode,
            self.series.sleep.setting(),
            self.repeat == Repeat::File,
            self.ab_loop != AbLoop::Off,
        )
    }

    pub(crate) fn next_autoplay_eligible(&self) -> bool {
        autoplay_eligible(
            self.next_autoplay_settings_enabled(),
            self.series.next.has_trigger(),
            self.series.next.is_candidate(),
            self.series.next.is_cancelled(),
        )
    }

    /// Returns true when the countdown advanced playback to the next file.
    pub(crate) fn tick_next(&mut self, now: u64) -> bool {
        self.series
            .next
            .set_enabled(self.next_autoplay_settings_enabled());
        match self
            .series
            .next
            .update(self.st.position, self.st.paused, now)
        {
            NextView::Hidden => {
                self.series.next_counting = false;
                self.show_next(None, now);
            }
            NextView::Counting { remaining_ms } => {
                self.series.next_counting = true;
                self.show_next(Some(remaining_ms), now);
            }
            NextView::PlayNow => {
                log::info!("next episode: countdown ended, playing");
                self.series.next_counting = false;
                self.show_next(None, now);
                self.step_file(true, true);
                return true;
            }
        }
        false
    }

    pub(super) fn show_next(&mut self, remaining_ms: Option<u64>, now_ms: u64) {
        let was_shown = self.series.next_shown;
        let running = !self.st.paused && !self.overlay_open();
        let captured_at = self.epoch + Duration::from_millis(now_ms);
        let next =
            remaining_ms
                .zip(self.series.next_label.as_deref())
                .map(|(remaining, episode)| {
                    PromptButton::next(
                        strings::text(Key::NextEpisodeButton),
                        strings::text_with(Key::NextEpisodeTitle, &[("episode", episode)]),
                        CountdownClock::new(remaining, captured_at, running),
                    )
                });
        self.series.next_shown = next.is_some();
        if !was_shown && next.is_none() {
            return;
        }
        if !was_shown
            && let Some(description) = next.as_ref().and_then(|b| b.description.as_deref())
        {
            log::info!("next episode: button shown");
            self.uia_announce(description);
        }
        if let Some(ui) = self.ui.as_mut() {
            ui.set_next(next);
            self.needs_commit = true;
        }
        if self.next_countdown_animating() {
            self.arm_anim_timer();
        }
        if was_shown != self.series.next_shown {
            self.focus_prompt_lost();
            self.uia_sync_bar_events();
        }
    }

    /// Escape cancels the visible countdown, including with focus or in fullscreen.
    /// Enter plays immediately when no other control has focus.
    pub(crate) fn next_prompt_key(&mut self, vk: u16, mods: Mods, repeat: bool) -> bool {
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

    pub(crate) fn next_play_now(&mut self) {
        let now = self.series_now_ms();
        let following = self.following_episode();
        self.series.next.set_candidate(following.is_some());
        self.series.next_label = following;
        let enabled = self.next_autoplay_settings_enabled();
        self.series.next.set_enabled(enabled);
        if self.series.next_label.is_none() || !enabled || !self.series_prompts_allowed() {
            self.series.next_counting = false;
            self.show_next(None, now);
            return;
        }
        if self.series.next.play_now() {
            log::info!("next episode: playing now");
            self.series.next_counting = false;
            self.show_next(None, now);
            self.step_file(true, true);
        }
    }

    /// Cancel: the file plays to its end and playback stops there.
    fn next_cancel(&mut self) {
        let now = self.series_now_ms();
        log::info!("next episode: cancelled");
        self.series.next.cancel();
        self.series.next_counting = false;
        self.show_next(None, now);
        self.tick_skip(now);
        self.osd(Osd::Text(Key::NextEpisodeCancelled));
    }

    /// A file reached its end: what the playlist should do.
    pub(crate) fn series_file_ended(&mut self) -> FileEnd {
        let held = self.series.held_end.take();
        let is_last = self.is_last_file();
        if self.series.sleep.file_ended(is_last) {
            self.sleep_fire();
            return FileEnd::Stop;
        }
        let following = self.following_episode();
        self.series.next.set_candidate(following.is_some());
        self.series.next_label = following;
        self.series
            .next
            .set_enabled(self.next_autoplay_settings_enabled());
        let selection = self.plays_selection();
        let next_due = self.series.next_counting || self.next_autoplay_eligible();
        let overlay_held = overlay_holds_next(self.overlay_open(), next_due, selection);
        if overlay_held {
            log::info!("next episode: file ended while overlay open, stopping");
            self.series.next.cancel();
            self.series.next_counting = false;
            self.show_next(None, self.series_now_ms());
            return FileEnd::Stop;
        }
        let next_finished_at_eof = self.series.next.file_ended();
        let decision = decide_file_end(FileEndFacts {
            sleep_stopped: self.series.sleep_stopped,
            overlay_held: false,
            next_finished_at_end: next_finished_at_eof,
            next_cancelled: self.series.next.is_cancelled(),
            sleep_plays_through: self.series.sleep.plays_through(),
            is_last,
            in_pip: self.win.is_pip(),
            autoplay_eligible: self.next_autoplay_eligible(),
            next_started: false,
            selection,
            repeat: self.repeat,
            can_step: self.can_step_file(true),
            question_open: self.speech_asks(),
            held: held.is_some(),
        });
        if next_finished_at_eof {
            self.series.next_counting = false;
            self.show_next(None, self.series_now_ms());
        }
        // A countdown that finished with the file starts nothing when the sleep timer says stop.
        if decision == FileEnd::Advanced {
            log::info!("file ended, playing the next one (selection: {selection})");
            self.step_file(true, true);
        } else if decision == FileEnd::Wait {
            self.hold_end(HeldEnd::Here);
        }
        decision
    }

    /// The next file waits for the answer to an open question; the clock looks for it.
    fn hold_end(&mut self, end: HeldEnd) {
        log::info!("file ended under a question: the next one waits");
        self.series.held_end = Some(end);
        self.series_ensure_timer();
    }

    /// One beat for an end that waits for an answer.
    pub(super) fn decide_held_end(&mut self) {
        let Some(held) = self.series.held_end else {
            return;
        };
        let at_end = self.st.eof_reached && self.has_media && !self.loading;
        let casting = self.cast_active();
        match held_end_plan(held, self.speech_asks(), at_end, self.st.paused, casting) {
            HeldEndPlan::Keep => {}
            HeldEndPlan::Forget => self.series.held_end = None,
            HeldEndPlan::Decide if held == HeldEnd::Here => {
                self.series_file_ended();
            }
            HeldEndPlan::Decide => {
                self.cast_goes_on();
            }
        }
    }

    fn plays_selection(&self) -> bool {
        self.engine.player().is_some_and(|p| p.plays_selection())
    }

    /// The file being cast reached its end on the TV: whether the next one goes there now.
    pub(crate) fn series_tv_ended(&mut self) -> bool {
        let held = self.series.held_end.take();
        let is_last = self.is_last_file();
        let decision = decide_tv_end(FileEndFacts {
            sleep_stopped: self.series.sleep_stopped || self.series.sleep.waits_for_end(is_last),
            next_cancelled: self.series.next.is_cancelled(),
            is_last,
            selection: self.plays_selection(),
            repeat: self.repeat,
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
