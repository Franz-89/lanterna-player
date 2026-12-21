//! Series playback on the Windows side: the skip button, the next-episode button and the sleep
//! timer. The rules (which chapters skip, when the button appears, what the timer waits for) are in
//! the core; this folder keeps the clock, draws the prompts and carries out the actions.

pub(crate) mod intro;
mod next;
pub(crate) use next::FileEnd;
pub(crate) mod prompts;
mod skip;
pub(crate) mod sleep;

use crate::app::{App, TIMER_SERIES};
use crate::platform::power::{Power, SystemPower};
use lanterna_core::MediaProfile;
use lanterna_core::media::chapters::{ChapterKind, skip_segments};
use lanterna_core::media::next_episode::{NextEpisode, trigger_position};
use lanterna_core::media::skip::SkipTracker;
use lanterna_core::media::sleep::{SleepAction, SleepTimer};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// How often the clock of this feature runs while a file or a timer needs it.
const TICK_MS: u32 = 250;

/// What the skip prompt shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SkipShown {
    Hidden,
    /// The button for a chapter of this kind.
    Offer(ChapterKind),
    /// The message and the undo button after an automatic skip.
    Undo(ChapterKind),
}

/// The countdown before suspend or shutdown.
pub(crate) struct PowerCountdown {
    /// Tells the answer of this dialog from a late one of an earlier dialog.
    pub id: u64,
    /// The file that was open when the countdown began.
    pub path: Option<String>,
    pub action: SleepAction,
    /// Clock reading (ms) at which the PC goes down.
    pub deadline_ms: u64,
    /// Closes the dialog.
    pub stop: Arc<AtomicBool>,
    /// The deadline passed: the dialog was closed by us, not by the user.
    pub expired: bool,
    /// The last whole second shown.
    pub shown_secs: u32,
}

/// The volume the sleep timer is fading, and the value to give back.
#[derive(Debug, Default)]
pub(crate) struct Fade {
    pub base: Option<f64>,
}

pub(crate) struct SeriesState {
    pub skip: SkipTracker,
    pub intro: intro::IntroState,
    pub next: NextEpisode,
    pub sleep: SleepTimer,
    pub power: Box<dyn Power>,
    pub countdown: Option<PowerCountdown>,
    pub countdown_seq: u64,
    /// The timer just ran out and the pause it asked for has not been reported yet: the
    /// next-episode countdown and the end of the file are held.
    pub sleep_stopped: bool,
    pub fade: Fade,
    pub skip_shown: SkipShown,
    /// Text of the skip prompt's message as last shown.
    pub skip_message: Option<String>,
    /// What an automatic skip skipped, for the undo message.
    pub auto_kind: Option<ChapterKind>,
    /// The following episode of the open file, when the next file of the playlist is one.
    pub next_label: Option<String>,
    pub next_shown: bool,
    pub next_counting: bool,
    pub ticking: bool,
}

impl SeriesState {
    pub(crate) fn new() -> Self {
        Self::with_power(Box::new(SystemPower))
    }

    pub(crate) fn with_power(power: Box<dyn Power>) -> Self {
        Self {
            skip: SkipTracker::default(),
            intro: intro::IntroState::default(),
            next: NextEpisode::new(None),
            sleep: SleepTimer::default(),
            power,
            countdown: None,
            countdown_seq: 0,
            sleep_stopped: false,
            fade: Fade::default(),
            skip_shown: SkipShown::Hidden,
            skip_message: None,
            auto_kind: None,
            next_label: None,
            next_shown: false,
            next_counting: false,
            ticking: false,
        }
    }
}

/// What one beat of the clock does with the prompts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TickPlan {
    /// Run the next-episode and skip ticks.
    Prompts,
    /// The sleep timer ran out in this beat or its pause is still on its way: no tick may start a
    /// file; the prompts go.
    Sleeping,
    /// The prompts may not show: they wait and hide.
    Held,
}

pub(crate) fn tick_plan(sleep_fired: bool, prompts_allowed: bool) -> TickPlan {
    if sleep_fired {
        TickPlan::Sleeping
    } else if prompts_allowed {
        TickPlan::Prompts
    } else {
        TickPlan::Held
    }
}

impl App {
    /// The clock of this feature, in milliseconds.
    pub(crate) fn series_now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    /// A new file is open: its skippable chapters, the next-episode trigger and the following episode.
    pub(crate) fn series_loaded(&mut self) {
        let Some(info) = self.info.as_ref() else {
            return;
        };
        let series = MediaProfile::for_info(info).series;
        let segments = if series {
            skip_segments(&info.chapters, info.duration)
        } else {
            Vec::new()
        };
        let trigger = series
            .then(|| trigger_position(&segments, info.duration))
            .flatten();
        self.series.skip = SkipTracker::new(segments, self.settings.skip_intro);
        self.series.next = NextEpisode::new(trigger);
        self.series.next_counting = false;
        self.series.auto_kind = None;
        self.series.sleep_stopped = false;
        // Whoever opens another file is awake; late events of the open file are not that.
        let awake = self
            .series
            .countdown
            .as_ref()
            .is_some_and(|c| sleep::other_load(c.path.as_deref(), &info.path));
        if awake {
            self.end_countdown_cancelled("another file was opened");
        }
        self.series_hide_prompts();
        self.intro_loaded();
        self.series_playlist_changed();
        self.series_ensure_timer();
    }

    /// Builds the skip ranges again from the chapters and, when the file has no intro chapter, the
    /// intro found by sound.
    pub(crate) fn series_rebuild_skip(&mut self) {
        let Some(info) = self.info.as_ref() else {
            return;
        };
        let segments = if MediaProfile::for_info(info).series {
            skip_segments(&info.chapters, info.duration)
        } else {
            Vec::new()
        };
        let path = std::path::PathBuf::from(&info.path);
        self.series.skip = SkipTracker::new(segments, self.settings.skip_intro);
        self.intro_reapply(&path);
        self.series_hide_prompts();
        self.series_ensure_timer();
    }

    /// The playlist changed (a file opened, shuffle, repeat, rows added, removed or moved): is the
    /// next file the following episode of this one?
    pub(crate) fn series_playlist_changed(&mut self) {
        let following = self.following_episode();
        self.series.next.set_candidate(following.is_some());
        self.series.next_label = following;
        if self.series.next_shown {
            if self.series_prompts_allowed() {
                let now = self.series_now_ms();
                if !self.tick_next(now) {
                    self.tick_skip(now);
                }
            } else {
                self.series_hide_prompts();
            }
        }
        self.series_ensure_timer();
    }

    /// The open file went away (it failed or was closed): whoever closes it is awake, and a fade in
    /// progress gives the volume back.
    pub(crate) fn series_file_gone(&mut self, why: &str) {
        self.end_countdown_cancelled(why);
        self.restore_volume();
    }

    /// Whether the current file is the last one a step forward can reach.
    pub(crate) fn is_last_file(&self) -> bool {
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

    /// Starts the clock when something needs it. The clock runs only while a skippable chapter, an
    /// armed next-episode button, a visible prompt or the sleep timer has work to do.
    pub(crate) fn series_ensure_timer(&mut self) {
        if self.series.ticking || !self.series_needs_timer() {
            return;
        }
        // SAFETY: plain timer call on our own window.
        let started = unsafe { SetTimer(Some(self.hwnd), TIMER_SERIES, TICK_MS, None) } != 0;
        self.series.ticking = started;
    }

    fn series_needs_timer(&self) -> bool {
        let skipping = self.settings.skip_intro != lanterna_core::SkipMode::Never
            && !self.series.skip.is_empty();
        let next = self.settings.auto_next_episode
            && self.series.next.has_trigger()
            && self.series.next.is_candidate()
            && !self.series.next.is_cancelled();
        let shown = self.series.skip_shown != SkipShown::Hidden || self.series.next_shown;
        (self.has_media && (skipping || next || shown))
            || self.series.sleep.is_active()
            || self.series.countdown.is_some()
            || self.series.fade.base.is_some()
    }

    /// Whether any modal overlay panel (gear, settings, about, shortcuts, playlist, etc.) is open
    /// or still fading out.
    pub(crate) fn overlay_open(&self) -> bool {
        self.settings_open || self.ui.as_ref().is_some_and(crate::draw::Ui::settings_open)
    }

    /// Whether the prompts over the video may show now.
    pub(crate) fn series_prompts_allowed(&self) -> bool {
        self.has_media
            && !self.loading
            && self.profile.series
            && !self.win.is_pip()
            && !self.cast_active()
            && !self.st.eof_reached
            && !self.overlay_open()
    }

    pub fn on_series_timer(&mut self) {
        let now = self.series_now_ms();
        let fired = self.tick_sleep(now);
        match tick_plan(
            fired || self.series.sleep_stopped,
            self.series_prompts_allowed(),
        ) {
            TickPlan::Prompts => {
                if !self.tick_next(now) {
                    self.tick_skip(now);
                }
            }
            // Pausing is asynchronous: no tick may start a file or skip in the beat the timer
            // fired, and the prompts go.
            TickPlan::Sleeping => {
                // The countdown does not run while the pause is on its way.
                self.series.next.hold(now);
                self.series_hide_prompts();
            }
            TickPlan::Held => {
                // Hidden prompts do not use up the automatic skip or the countdown.
                self.series.skip.hold(now);
                self.series.next.hold(now);
                self.series_hide_prompts();
            }
        }
        if !self.series_needs_timer() {
            // SAFETY: plain timer call on our own window.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_SERIES);
            }
            self.series.ticking = false;
        }
        self.refresh_gear_if_changed();
        self.flush();
    }

    /// Removes both prompts.
    pub(crate) fn series_hide_prompts(&mut self) {
        self.series.skip_shown = SkipShown::Hidden;
        self.series.skip_message = None;
        self.series.next_shown = false;
        if let Some(ui) = self.ui.as_mut()
            && !ui.prompts.is_empty()
        {
            ui.clear_prompts();
            self.needs_commit = true;
        }
        self.focus_prompt_lost();
    }

    /// A prompt that had the pointer or the press went away.
    fn focus_prompt_lost(&mut self) {
        let gone = |id: Option<crate::draw::widgets::WidgetId>| {
            id.is_some_and(|id| {
                id.is_prompt()
                    && self
                        .ui
                        .as_ref()
                        .is_none_or(|u| u.prompts.widget(id).is_none())
            })
        };
        if gone(self.hover) {
            self.hover = None;
        }
        if gone(self.pressed) {
            self.pressed = None;
        }
        if gone(self.focus) {
            self.reconcile_focus();
        }
        self.sync_bar_tooltip();
        self.update_tooltip();
    }
}

#[cfg(test)]
mod tests;
