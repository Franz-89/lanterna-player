//! Series playback of one window: the skip button, the next-episode countdown, the sleep timer with its
//! power countdown, and the intro found by sound. The rules of each piece live beside this module
//! (`skip`, `next_episode`, `sleep`, `file_end`, `prompts`, `intro`); this object owns their state and
//! the order in which they act.
//!
//! The app tells it what happens and passes what it knows at that moment ([`Facts`]); every call returns
//! the things to do ([`Effect`]), in order. The app keeps the clock (one [`SeriesSession::tick`] each
//! [`TICK_MS`] while [`SeriesSession::needs_clock`]), draws the buttons, shows the dialog and the notices,
//! and talks to the player and the system. It runs the effects after the call returned, so an effect may
//! call back into the session.
//!
//! `L` names a load of a file, as the app does: a request decided for one load is never carried out on
//! another.

mod facts;
mod intro;
mod next;
mod notice;
mod power;
mod skip;

pub use facts::{Effect, Facts, NextButton, OpenFile};
pub use intro::{IntroFile, MarkAudio, intro_file};
pub use notice::{Notice, power_question};

use super::chapters::{ChapterKind, SkipSegment, skip_segments};
use super::file_end::HeldEnd;
use super::next_episode::{NextEpisode, trigger_position};
use super::prompts::{PromptFacts, TickPlan, prompts_allowed, tick_plan};
use super::skip::{SkipShown, SkipTracker};
use super::sleep::SleepTimer;
use crate::settings::SkipMode;
use power::{PowerCountdown, SleepHold};

/// How often the app calls [`SeriesSession::tick`] while [`SeriesSession::needs_clock`].
pub const TICK_MS: u64 = 250;

pub struct SeriesSession<L> {
    /// The open file; `None` when nothing is open.
    load: Option<L>,
    duration: f64,
    /// The skippable chapters of the open file, without the intro found by sound.
    chapters: Vec<SkipSegment>,
    skip: SkipTracker,
    skip_shown: SkipShown,
    /// Whole seconds before the automatic skip, as last shown.
    skip_in_secs: Option<u64>,
    /// What an automatic skip skipped, for the undo message.
    auto_kind: Option<ChapterKind>,
    next: NextEpisode,
    /// The following episode of the open file, when the next file of the playlist is one.
    next_label: Option<String>,
    next_shown: bool,
    next_counting: bool,
    /// The next file was asked for from this one: the end of this one does not ask for it again.
    next_started: bool,
    /// The file ended while a question was open: the next one waits for the answer.
    held_end: Option<HeldEnd>,
    sleep: SleepTimer,
    hold: SleepHold,
    /// The player holds a fade factor below 1.
    fading: bool,
    countdown: Option<PowerCountdown<L>>,
    countdown_seq: u64,
    intro: intro::IntroState,
    out: Vec<Effect<L>>,
}

impl<L> Default for SeriesSession<L> {
    fn default() -> Self {
        Self {
            load: None,
            duration: 0.0,
            chapters: Vec::new(),
            skip: SkipTracker::default(),
            skip_shown: SkipShown::Hidden,
            skip_in_secs: None,
            auto_kind: None,
            next: NextEpisode::new(None),
            next_label: None,
            next_shown: false,
            next_counting: false,
            next_started: false,
            held_end: None,
            sleep: SleepTimer::default(),
            hold: SleepHold::None,
            fading: false,
            countdown: None,
            countdown_seq: 0,
            intro: intro::IntroState::default(),
            out: Vec::new(),
        }
    }
}

impl<L: Copy + PartialEq> SeriesSession<L> {
    fn take(&mut self) -> Vec<Effect<L>> {
        std::mem::take(&mut self.out)
    }

    fn notice(&mut self, notice: Notice) {
        self.out.push(Effect::Notice(notice));
    }

    /// A new file is open. `following`: the label of the next file of the playlist when it is the
    /// following episode.
    pub fn loaded(
        &mut self,
        file: OpenFile<'_, L>,
        following: Option<String>,
        f: &Facts,
    ) -> Vec<Effect<L>> {
        self.reset_file();
        if file.series {
            self.chapters = skip_segments(file.chapters, file.duration);
            self.next = NextEpisode::new(trigger_position(&self.chapters, file.duration));
        }
        self.skip = SkipTracker::new(self.chapters.clone(), f.skip_mode);
        self.duration = file.duration;
        self.load = Some(file.load);
        // Whoever opens another file is awake. The same file loaded again is not that: the original comes
        // back by itself when its preview fails (one opened again by hand came through `file_requested`).
        let same_file = self.is_open_path(file.path);
        if let Some(c) = self.countdown.as_mut()
            && same_file
        {
            c.load = Some(file.load);
        } else if self
            .countdown
            .as_ref()
            .is_some_and(|c| c.load != Some(file.load))
        {
            self.cancel_power("another file was opened");
        }
        self.hide_prompts();
        self.set_following(following);
        self.intro_loaded(file.path, file.series, file.intro, f);
        self.take()
    }

    /// The open file reloaded as its preview: the same file under a new load, which keeps its skips, its
    /// next episode and a power countdown. A file the user opens again is [`Self::loaded`].
    pub fn preview_loaded(&mut self, load: L) {
        let old = self.load.replace(load);
        if let Some(c) = self.countdown.as_mut()
            && c.load == old
        {
            c.load = Some(load);
        }
        self.close_intro();
    }

    /// The file went away: it failed, or nothing is open any more.
    pub fn closed(&mut self) -> Vec<Effect<L>> {
        self.reset_file();
        self.close_intro();
        // Whoever closes the file or whose file failed is awake.
        self.cancel_power("the file was closed");
        self.restore_volume();
        self.hide_prompts();
        self.take()
    }

    fn reset_file(&mut self) {
        self.load = None;
        self.duration = 0.0;
        self.chapters = Vec::new();
        self.skip = SkipTracker::default();
        self.auto_kind = None;
        self.next = NextEpisode::new(None);
        self.next_label = None;
        self.next_counting = false;
        self.next_started = false;
        self.held_end = None;
        self.hold = SleepHold::None;
    }

    /// Another file was asked for, or a request for one was refused: whoever did it is awake.
    pub fn file_requested(&mut self) -> Vec<Effect<L>> {
        self.cancel_power("another file was requested");
        self.take()
    }

    /// A TV plays now.
    pub fn cast_started(&mut self) -> Vec<Effect<L>> {
        self.close_intro();
        self.cancel_power("a cast started");
        self.restore_volume();
        self.hide_prompts();
        self.take()
    }

    /// The playlist changed (a file opened, shuffle, repeat, rows added, removed or moved).
    pub fn playlist_changed(&mut self, following: Option<String>, f: &Facts) -> Vec<Effect<L>> {
        self.set_following(following);
        if self.next_shown {
            self.refresh_prompts(f);
        }
        self.take()
    }

    /// A setting the buttons depend on changed: skip mode, automatic next episode, repeat, A-B loop.
    pub fn settings_changed(&mut self, f: &Facts) -> Vec<Effect<L>> {
        self.cancel_waiting_if_action_changed(f);
        self.refresh_prompts(f);
        self.take()
    }

    /// Playback was paused or resumed, or reached or left its end.
    pub fn state_changed(&mut self, f: &Facts) -> Vec<Effect<L>> {
        self.cancel_waiting_if_resumed(f);
        self.hold = self.hold.advance(f.paused, f.now_ms);
        if self.next_shown || !self.prompts_may_run(f) {
            self.refresh_prompts(f);
        }
        self.take()
    }

    /// A panel covers the buttons before the next beat: what they counted stands still.
    pub fn prompts_covered(&mut self, f: &Facts) -> Vec<Effect<L>> {
        self.hold_prompts(f);
        self.take()
    }

    /// Whether the clock has work: a skippable chapter, an armed countdown, a visible button, the sleep
    /// timer.
    pub fn needs_clock(&self, f: &Facts) -> bool {
        let skipping = f.skip_mode != SkipMode::Never && !self.skip.is_empty();
        let next = f.auto_next
            && self.next.has_trigger()
            && self.next.is_candidate()
            && !self.next.is_cancelled();
        let shown = self.skip_shown != SkipShown::Hidden || self.next_shown;
        (f.has_media && (skipping || next || shown))
            || self.sleep.is_active()
            || self.hold.is_pausing()
            || self.countdown.is_some()
            || self.fading
            || self.held_end.is_some()
    }

    /// One beat of the clock.
    pub fn tick(&mut self, f: &Facts) -> Vec<Effect<L>> {
        let fired = self.tick_sleep(f);
        self.hold = self.hold.advance(f.paused, f.now_ms);
        // Pausing is asynchronous: in the beat the timer fired, and while its pause lasts, nothing may
        // start a file or seek. Hidden prompts do not use up the automatic skip or the countdown.
        if !fired && self.prompts_may_run(f) {
            self.run_prompts(f);
        } else {
            self.hold_prompts(f);
        }
        self.decide_held_end(f);
        self.take()
    }

    fn prompts_may_run(&self, f: &Facts) -> bool {
        let allowed = prompts_allowed(PromptFacts {
            has_media: f.has_media,
            loading: f.loading,
            series_profile: f.series_profile,
            pip: f.pip,
            casting: f.casting,
            eof_reached: f.eof_reached,
            overlay_open: f.overlay_open,
            question_open: f.question_open,
        });
        tick_plan(self.hold.is_held(), allowed) == TickPlan::Prompts
    }

    fn refresh_prompts(&mut self, f: &Facts) {
        if self.prompts_may_run(f) {
            self.run_prompts(f);
        } else {
            self.hide_prompts();
        }
    }

    fn run_prompts(&mut self, f: &Facts) {
        if !self.tick_next(f) {
            self.tick_skip(f);
        }
    }

    fn hold_prompts(&mut self, f: &Facts) {
        self.skip.hold(f.now_ms);
        self.next.hold(f.now_ms);
        self.hide_prompts();
    }

    fn hide_prompts(&mut self) {
        self.show_skip(SkipShown::Hidden, None);
        self.show_next(None);
    }

    fn set_following(&mut self, following: Option<String>) {
        self.next.set_candidate(following.is_some());
        self.next_label = following;
    }
}

#[cfg(test)]
mod tests;
