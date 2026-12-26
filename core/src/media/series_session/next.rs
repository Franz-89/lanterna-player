//! The next-episode countdown, and what the end of a file means.

use super::{Effect, Facts, NextButton, Notice, SeriesSession};
use crate::library::playlist::Repeat;
use crate::media::file_end::{
    FileEnd, FileEndFacts, HeldEnd, HeldEndPlan, decide_file_end, decide_tv_end, held_end_plan,
    overlay_holds_next,
};
use crate::media::next_episode::NextView;
use crate::media::prompts::{autoplay_eligible, autoplay_settings_enabled};

impl<L: Copy + PartialEq> SeriesSession<L> {
    /// The countdown button is on screen.
    pub fn next_shown(&self) -> bool {
        self.next_shown
    }

    fn autoplay_settings(&self, f: &Facts) -> bool {
        autoplay_settings_enabled(
            f.auto_next,
            self.sleep.setting(),
            f.repeat == Repeat::File,
            f.ab_loop,
        )
    }

    pub(super) fn autoplay_eligible(&self, f: &Facts) -> bool {
        autoplay_eligible(
            self.autoplay_settings(f),
            self.next.has_trigger(),
            self.next.is_candidate(),
            self.next.is_cancelled(),
        )
    }

    /// Returns whether the countdown ran out and the next file was asked for.
    pub(super) fn tick_next(&mut self, f: &Facts) -> bool {
        self.next.set_enabled(self.autoplay_settings(f));
        match self.next.update(f.position, f.paused, f.now_ms) {
            NextView::Hidden => {
                self.next_counting = false;
                self.show_next(None);
                false
            }
            NextView::Counting { remaining_ms } => {
                self.next_counting = true;
                self.show_next(Some((remaining_ms, f)));
                false
            }
            NextView::PlayNow => {
                log::info!("next episode: countdown ended, playing");
                self.next_counting = false;
                self.show_next(None);
                self.play_next(false);
                true
            }
        }
    }

    pub(super) fn show_next(&mut self, counting: Option<(u64, &Facts)>) {
        let was_shown = self.next_shown;
        let button = counting
            .zip(self.next_label.clone())
            .map(|((remaining_ms, f), episode)| NextButton {
                remaining_ms,
                now_ms: f.now_ms,
                running: !f.paused && !f.overlay_open,
                episode,
                appeared: !was_shown,
            });
        self.next_shown = button.is_some();
        if !was_shown && button.is_none() {
            return;
        }
        if !was_shown {
            log::info!("next episode: button shown");
        }
        self.out.push(Effect::Next(button));
    }

    fn play_next(&mut self, at_end: bool) {
        self.next_started = true;
        if let Some(load) = self.load {
            self.out.push(Effect::PlayNext { load, at_end });
        }
    }

    /// The button, or Enter: starts the following episode now, after checking that it is still due.
    pub fn next_play_now(&mut self, following: Option<String>, f: &Facts) -> Vec<Effect<L>> {
        self.set_following(following);
        let enabled = self.autoplay_settings(f);
        self.next.set_enabled(enabled);
        if !self.next.is_candidate() || !enabled || !self.prompts_may_run(f) {
            self.next_counting = false;
            self.show_next(None);
        } else if self.next.play_now() {
            log::info!("next episode: playing now");
            self.next_counting = false;
            self.show_next(None);
            self.play_next(false);
        }
        self.take()
    }

    /// Escape: the file plays to its end and playback stops there.
    pub fn next_cancel(&mut self, f: &Facts) -> Vec<Effect<L>> {
        log::info!("next episode: cancelled");
        self.next.cancel();
        self.next_counting = false;
        self.show_next(None);
        self.tick_skip(f);
        self.notice(Notice::NextCancelled);
        self.take()
    }

    /// The open file reached its end here: what that means for the playlist.
    pub fn file_ended(
        &mut self,
        following: Option<String>,
        f: &Facts,
    ) -> (FileEnd, Vec<Effect<L>>) {
        self.set_following(following);
        let end = self.decide_end(f);
        (end, self.take())
    }

    fn decide_end(&mut self, f: &Facts) -> FileEnd {
        // Another file is on its way: the end of the old one decides nothing.
        if f.loading {
            return FileEnd::Continue;
        }
        let held = self.held_end.take();
        if self.sleep.file_ended(f.is_last) {
            self.sleep_fire(f);
            return FileEnd::Stop;
        }
        self.next.set_enabled(self.autoplay_settings(f));
        let next_due = self.next_counting || self.autoplay_eligible(f);
        if overlay_holds_next(f.overlay_open, next_due, f.selection) {
            log::info!("next episode: file ended while overlay open, stopping");
            self.next.cancel();
            self.next_counting = false;
            self.show_next(None);
            return FileEnd::Stop;
        }
        let finished = self.next.file_ended();
        let end = decide_file_end(FileEndFacts {
            sleep_stopped: self.hold.is_held(),
            overlay_held: false,
            next_finished_at_end: finished,
            next_cancelled: self.next.is_cancelled(),
            sleep_plays_through: self.sleep.plays_through(),
            is_last: f.is_last,
            in_pip: f.pip,
            autoplay_eligible: self.autoplay_eligible(f),
            next_started: self.next_started,
            selection: f.selection,
            repeat: f.repeat,
            can_step: f.can_step,
            question_open: f.question_open,
            held: held.is_some(),
        });
        if finished {
            self.next_counting = false;
            self.show_next(None);
        }
        match end {
            FileEnd::Advanced => {
                let selection = f.selection;
                log::info!("file ended, playing the next one (selection: {selection})");
                self.play_next(true);
            }
            FileEnd::Wait => self.hold_end(HeldEnd::Here),
            FileEnd::Stop | FileEnd::Continue => {}
        }
        end
    }

    /// The file being cast reached its end on the TV: whether the next one goes there now. A next file that
    /// waits for an answer comes later, as [`Effect::CastNext`].
    pub fn tv_ended(&mut self, f: &Facts) -> bool {
        let held = self.held_end.take();
        let end = decide_tv_end(FileEndFacts {
            sleep_stopped: self.hold.is_held() || self.sleep.waits_for_end(f.is_last),
            next_cancelled: self.next.is_cancelled(),
            is_last: f.is_last,
            selection: f.selection,
            repeat: f.repeat,
            can_step: f.can_step,
            question_open: f.question_open,
            held: held.is_some(),
            ..FileEndFacts::default()
        });
        if end == FileEnd::Wait {
            self.hold_end(HeldEnd::OnTv);
        }
        end == FileEnd::Advanced
    }

    fn hold_end(&mut self, end: HeldEnd) {
        log::info!("file ended under a question: the next one waits");
        self.held_end = Some(end);
    }

    /// One beat for an end that waits for an answer.
    pub(super) fn decide_held_end(&mut self, f: &Facts) {
        let Some(held) = self.held_end else {
            return;
        };
        let at_end = f.eof_reached && f.has_media && !f.loading;
        match held_end_plan(held, f.question_open, at_end, f.paused, f.casting) {
            HeldEndPlan::Keep => {}
            HeldEndPlan::Forget => self.held_end = None,
            HeldEndPlan::Decide if held == HeldEnd::Here => {
                self.decide_end(f);
            }
            // The app asks `tv_ended` again, which takes the held end.
            HeldEndPlan::Decide => self.out.push(Effect::CastNext),
        }
    }
}
