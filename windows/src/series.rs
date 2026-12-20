//! Series playback on the Windows side: the skip button, the next-episode card and the sleep
//! timer. The rules (which chapters skip, when the card appears, what the timer waits for) are in
//! the core; this folder keeps the clock, draws the prompts and carries out the actions.

mod next;
pub(crate) use next::FileEnd;
pub(crate) mod prompts;
mod skip;
pub(crate) mod sleep;

use crate::app::{App, TIMER_SERIES};
use crate::platform::power::{Power, SystemPower};
use lanterna_core::media::chapters::{ChapterKind, skip_segments};
use lanterna_core::media::formats::MediaKind;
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
    pub next: NextEpisode,
    pub sleep: SleepTimer,
    pub power: Box<dyn Power>,
    pub countdown: Option<PowerCountdown>,
    pub fade: Fade,
    pub skip_shown: SkipShown,
    /// Text of the skip prompt's message as last shown.
    pub skip_message: Option<String>,
    /// What an automatic skip skipped, for the undo message.
    pub auto_kind: Option<ChapterKind>,
    /// The following episode of the open file, when the next file of the playlist is one.
    pub next_label: Option<String>,
    pub next_shown: bool,
    pub ticking: bool,
}

impl SeriesState {
    pub(crate) fn new() -> Self {
        Self::with_power(Box::new(SystemPower))
    }

    pub(crate) fn with_power(power: Box<dyn Power>) -> Self {
        Self {
            skip: SkipTracker::default(),
            next: NextEpisode::new(None),
            sleep: SleepTimer::default(),
            power,
            countdown: None,
            fade: Fade::default(),
            skip_shown: SkipShown::Hidden,
            skip_message: None,
            auto_kind: None,
            next_label: None,
            next_shown: false,
            ticking: false,
        }
    }
}

impl App {
    /// The clock of this feature, in milliseconds.
    pub(crate) fn series_now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    /// A new file is open: its skippable chapters, the card's trigger and the following episode.
    pub(crate) fn series_loaded(&mut self) {
        let Some(info) = self.info.as_ref() else {
            return;
        };
        let video = info.kind != MediaKind::Audio;
        let segments = if video {
            skip_segments(&info.chapters, info.duration)
        } else {
            Vec::new()
        };
        let trigger = video
            .then(|| trigger_position(&segments, info.duration))
            .flatten();
        self.series.skip = SkipTracker::new(segments, self.settings.skip_intro);
        self.series.next = NextEpisode::new(trigger);
        self.series.auto_kind = None;
        self.series_hide_prompts();
        self.series_playlist_changed();
        self.series_ensure_timer();
    }

    /// The playlist changed: is the next file the following episode of this one?
    pub(crate) fn series_playlist_changed(&mut self) {
        let following = self.following_episode();
        self.series.next.set_candidate(following.is_some());
        self.series.next_label = following;
    }

    /// The row text of the next file when it is the following episode of the current one.
    fn following_episode(&self) -> Option<String> {
        if self
            .info
            .as_ref()
            .is_none_or(|i| i.kind == MediaKind::Audio)
        {
            return None;
        }
        let list = self.engine.player()?.playlist()?;
        let next = list.items().get(list.index() + 1)?;
        let current = list.current()?;
        lanterna_core::library::series::follows(current, next)
            .then(|| lanterna_core::library::series::playlist_label(next))
            .flatten()
    }

    /// Starts the clock when something needs it.
    pub(crate) fn series_ensure_timer(&mut self) {
        if self.series.ticking {
            return;
        }
        // SAFETY: plain timer call on our own window.
        let started = unsafe { SetTimer(Some(self.hwnd), TIMER_SERIES, TICK_MS, None) } != 0;
        self.series.ticking = started;
    }

    fn series_needs_timer(&self) -> bool {
        self.has_media
            || self.series.sleep.is_active()
            || self.series.countdown.is_some()
            || self.series.fade.base.is_some()
    }

    /// Whether the prompts over the video may show now.
    fn series_prompts_allowed(&self) -> bool {
        self.has_media
            && !self.loading
            && !self.win.audio
            && !self.win.is_pip()
            && !self.cast_active()
            && !self.st.eof_reached
    }

    pub fn on_series_timer(&mut self) {
        let now = self.series_now_ms();
        self.tick_sleep(now);
        if self.series_prompts_allowed() {
            self.tick_skip(now);
            self.tick_next(now);
        } else {
            self.series_hide_prompts();
        }
        if !self.series_needs_timer() {
            // SAFETY: plain timer call on our own window.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_SERIES);
            }
            self.series.ticking = false;
        }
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
    }
}

#[cfg(test)]
mod tests;
