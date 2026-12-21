//! The next-episode countdown and its play and cancel actions.

use std::rc::Rc;

use adw::prelude::*;
use std::time::Duration;

use lanterna_core::Repeat;
use lanterna_core::media::next_episode::NextView;
use lanterna_core::media::sleep::SleepSetting;

use super::prompts::{CountdownClock, Prompt};
use crate::app::state::Inner;
use crate::controls::layout::WidgetId;
use crate::controls::model::AbLoop;
use crate::i18n::{self, Key as Text};
use crate::input::{Key, Mods};
use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PromptKeyAction {
    Cancel,
    PlayNow,
}

/// Only fresh, unmodified Escape or Enter presses act on the next-episode prompt.
pub(super) fn decide_next_prompt_key(
    key: Key,
    mods: Mods,
    repeat: bool,
    has_focus: bool,
    prompt_active: bool,
) -> Option<PromptKeyAction> {
    if !prompt_active || repeat || mods.ctrl || mods.alt || mods.shift {
        return None;
    }
    match key {
        Key::Escape => Some(PromptKeyAction::Cancel),
        Key::Enter if !has_focus => Some(PromptKeyAction::PlayNow),
        _ => None,
    }
}

/// What the end of a file in picture-in-picture needs to know: no button or countdown shows there,
/// but the file plays to its real end and the next episode then starts by itself when the
/// countdown would have been allowed in the normal window.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct PipEnd {
    pub in_pip: bool,
    /// "Next episode automatically" is on and neither repeat file, an A-B loop nor an end-of-file
    /// sleep timer forbids it.
    pub autoplay_allowed: bool,
    /// The next file is the following episode.
    pub following_episode: bool,
    /// The file has a countdown trigger (it is long enough).
    pub has_trigger: bool,
    /// The next episode was already started (by Enter, or by this end).
    pub started: bool,
}

impl PipEnd {
    fn plays_on(self) -> bool {
        self.in_pip
            && self.autoplay_allowed
            && self.following_episode
            && self.has_trigger
            && !self.started
    }
}

pub(super) fn decide_file_end(
    sleep_stopped: bool,
    overlay_held: bool,
    next_finished_at_eof: bool,
    next_cancelled: bool,
    sleep_plays_through: bool,
    is_last: bool,
    pip: PipEnd,
) -> FileEnd {
    if sleep_stopped || overlay_held {
        return FileEnd::Stop;
    }
    if next_finished_at_eof {
        return FileEnd::Advanced;
    }
    if next_cancelled {
        return FileEnd::Stop;
    }
    if pip.plays_on() {
        return FileEnd::Advanced;
    }
    if sleep_plays_through && !is_last {
        return FileEnd::Advanced;
    }
    FileEnd::Continue
}

/// What the end of a file means for the playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileEnd {
    /// The next file was started.
    Advanced,
    /// Playback stays at the end: the timer ran out or the next episode was cancelled.
    Stop,
    /// Nothing from this feature; the usual end-of-file rules apply.
    Continue,
}

impl Inner {
    pub(crate) fn next_autoplay_settings_enabled(&self) -> bool {
        self.controller.settings().auto_next_episode
            && self.series.borrow().sleep.setting() != SleepSetting::EndOfFile
            && self.controller.repeat() != Repeat::File
            && self.s.borrow().ab_loop == AbLoop::Off
    }

    pub(crate) fn next_autoplay_eligible(&self) -> bool {
        let enabled = self.next_autoplay_settings_enabled();
        let sr = self.series.borrow();
        enabled && sr.next.has_trigger() && sr.next.is_candidate() && !sr.next.is_cancelled()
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
        match decide_next_prompt_key(key, mods, repeat, has_focus, active) {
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
        let overlay_held = self.s.borrow().panel_open
            && (self.series.borrow().next_counting || self.next_autoplay_eligible());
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
        let pip = {
            let sr = self.series.borrow();
            PipEnd {
                in_pip: crate::pip::is_pip(),
                autoplay_allowed: enabled,
                following_episode: sr.next.is_candidate(),
                has_trigger: sr.next.has_trigger(),
                started: sr.next_started,
            }
        };
        let sleep_held = self.series.borrow().sleep_hold.is_held();
        let decision = decide_file_end(
            sleep_held,
            false,
            finished,
            cancelled,
            plays_through,
            is_last,
            pip,
        );
        if finished {
            self.series.borrow_mut().next_counting = false;
            self.show_next(None, self.series_now_ms());
        }
        if decision == FileEnd::Advanced {
            log::info!("next episode: file ended, playing next");
            self.play_following_episode();
        }
        decision
    }
}
