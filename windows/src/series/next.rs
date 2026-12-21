//! The next-episode countdown and its play and cancel actions.

use crate::app::App;
use crate::controls::osd::Osd;
use crate::draw::widgets::WidgetId;
use crate::input::Mods;
use crate::panels::settings::preferences::AbLoop;
use crate::series::prompts::{CountdownClock, PromptButton};
use crate::strings::{self, Key};
use lanterna_core::Repeat;
use lanterna_core::media::next_episode::NextView;
use lanterna_core::media::sleep::SleepSetting;
use std::time::Duration;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PromptKeyAction {
    Cancel,
    PlayNow,
}

/// Only fresh, unmodified Escape or Enter presses act on the next-episode prompt.
pub(super) fn decide_next_prompt_key(
    vk: u16,
    mods: Mods,
    repeat: bool,
    has_focus: bool,
    prompt_active: bool,
) -> Option<PromptKeyAction> {
    if !prompt_active || repeat || mods.ctrl || mods.alt || mods.shift {
        return None;
    }
    if vk == VK_ESCAPE.0 {
        Some(PromptKeyAction::Cancel)
    } else if vk == VK_RETURN.0 && !has_focus {
        Some(PromptKeyAction::PlayNow)
    } else {
        None
    }
}

/// What the end of a file means. In picture-in-picture no countdown can show, so a file that would
/// have had one (`pip_advance`: in picture-in-picture, and the following episode, the setting on, no
/// repeat or A-B loop, a trigger, not cancelled) plays to its real end and then the next episode
/// starts.
pub(super) fn decide_file_end(
    sleep_stopped: bool,
    overlay_held: bool,
    next_finished_at_eof: bool,
    next_cancelled: bool,
    sleep_plays_through: bool,
    is_last: bool,
    pip_advance: bool,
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
    if pip_advance {
        return FileEnd::Advanced;
    }
    if sleep_plays_through && !is_last {
        return FileEnd::Advanced;
    }
    FileEnd::Continue
}

impl App {
    pub(crate) fn next_autoplay_settings_enabled(&self) -> bool {
        self.settings.auto_next_episode
            && self.series.sleep.setting() != SleepSetting::EndOfFile
            && self.repeat != Repeat::File
            && self.ab_loop == AbLoop::Off
    }

    pub(crate) fn next_autoplay_eligible(&self) -> bool {
        self.next_autoplay_settings_enabled()
            && self.series.next.has_trigger()
            && self.series.next.is_candidate()
            && !self.series.next.is_cancelled()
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
        match decide_next_prompt_key(vk, mods, repeat, self.focus.is_some(), active) {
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
        let overlay_held =
            self.overlay_open() && (self.series.next_counting || self.next_autoplay_eligible());
        if overlay_held {
            log::info!("next episode: file ended while overlay open, stopping");
            self.series.next.cancel();
            self.series.next_counting = false;
            self.show_next(None, self.series_now_ms());
            return FileEnd::Stop;
        }
        let next_finished_at_eof = self.series.next.file_ended();
        let decision = decide_file_end(
            self.series.sleep_stopped,
            false,
            next_finished_at_eof,
            self.series.next.is_cancelled(),
            self.series.sleep.plays_through(),
            is_last,
            self.win.is_pip() && self.next_autoplay_eligible(),
        );
        if next_finished_at_eof {
            self.series.next_counting = false;
            self.show_next(None, self.series_now_ms());
        }
        // A countdown that finished with the file starts nothing when the sleep timer says stop.
        if decision == FileEnd::Advanced {
            log::info!("next episode: file ended, playing next");
            self.step_file(true, true);
        }
        decision
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_key_accepts_only_fresh_unmodified_presses() {
        let plain = Mods::default();
        let alt = Mods { alt: true, ..plain };
        let ctrl = Mods {
            ctrl: true,
            ..plain
        };
        let shift = Mods {
            shift: true,
            ..plain
        };
        assert_eq!(
            decide_next_prompt_key(VK_ESCAPE.0, plain, false, false, true),
            Some(PromptKeyAction::Cancel)
        );
        // Esc cancels even while another control holds focus.
        assert_eq!(
            decide_next_prompt_key(VK_ESCAPE.0, plain, false, true, true),
            Some(PromptKeyAction::Cancel)
        );
        // Repeated or modified Esc does not cancel.
        assert_eq!(
            decide_next_prompt_key(VK_ESCAPE.0, plain, true, false, true),
            None
        );
        assert_eq!(
            decide_next_prompt_key(VK_ESCAPE.0, ctrl, false, false, true),
            None
        );
        assert_eq!(
            decide_next_prompt_key(VK_ESCAPE.0, alt, false, false, true),
            None
        );
        // Enter plays only when fresh, unmodified and unfocused; Alt+Enter stays fullscreen.
        assert_eq!(
            decide_next_prompt_key(VK_RETURN.0, plain, false, false, true),
            Some(PromptKeyAction::PlayNow)
        );
        assert_eq!(
            decide_next_prompt_key(VK_RETURN.0, alt, false, false, true),
            None
        );
        assert_eq!(
            decide_next_prompt_key(VK_RETURN.0, shift, false, false, true),
            None
        );
        assert_eq!(
            decide_next_prompt_key(VK_RETURN.0, plain, true, false, true),
            None
        );
        assert_eq!(
            decide_next_prompt_key(VK_RETURN.0, plain, false, true, true),
            None
        );
        assert_eq!(
            decide_next_prompt_key(VK_ESCAPE.0, plain, false, false, false),
            None
        );
    }

    #[test]
    fn cancelled_countdown_stops_even_with_end_of_playlist_sleep_timer() {
        assert_eq!(
            decide_file_end(false, false, false, true, true, false, false),
            FileEnd::Stop
        );
        assert_eq!(
            decide_file_end(false, true, true, false, true, false, false),
            FileEnd::Stop
        );
        assert_eq!(
            decide_file_end(false, false, false, false, true, false, false),
            FileEnd::Advanced
        );
        assert_eq!(
            decide_file_end(false, false, true, false, false, false, false),
            FileEnd::Advanced
        );
        assert_eq!(
            decide_file_end(false, false, false, false, false, false, false),
            FileEnd::Continue
        );
    }

    #[test]
    fn picture_in_picture_starts_the_next_episode_only_when_the_countdown_was_allowed() {
        // Eligible: plays to its end, then the next episode starts.
        assert_eq!(
            decide_file_end(false, false, false, false, false, false, true),
            FileEnd::Advanced
        );
        // Cancelled with Esc before.
        assert_eq!(
            decide_file_end(false, false, false, true, false, false, true),
            FileEnd::Stop
        );
        // Setting off, or last episode: not eligible, the usual end rules apply.
        assert_eq!(
            decide_file_end(false, false, false, false, false, false, false),
            FileEnd::Continue
        );
        assert_eq!(
            decide_file_end(false, false, false, false, false, true, false),
            FileEnd::Continue
        );
        // The sleep timer fired in this file.
        assert_eq!(
            decide_file_end(true, false, false, false, false, false, true),
            FileEnd::Stop
        );
        // Also when the countdown finished together with the file.
        assert_eq!(
            decide_file_end(true, false, true, false, false, false, false),
            FileEnd::Stop
        );
        // A panel open holds it, as in the normal window.
        assert_eq!(
            decide_file_end(false, true, false, false, false, false, true),
            FileEnd::Stop
        );
        // Outside picture-in-picture eligibility alone changes nothing.
        assert_eq!(
            decide_file_end(false, false, false, false, false, false, false),
            FileEnd::Continue
        );
    }
}
