//! Series playback on the Linux side: the skip button, the next-episode button and the sleep
//! timer. The rules (which chapters skip, when the button appears, what the timer waits for) are in
//! the core; this folder keeps the clock, shows the prompts and carries out the actions. Same
//! behaviour as `windows/src/series.rs`.

pub(crate) mod intro;
mod next;
pub(crate) use next::FileEnd;
pub(crate) mod prompts;
mod skip;
pub(crate) mod sleep;

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use std::time::{Duration, Instant};

use gtk::glib;
use lanterna_core::MediaProfile;
use lanterna_core::media::chapters::{ChapterKind, skip_segments};
use lanterna_core::media::next_episode::{NextEpisode, trigger_position};
use lanterna_core::media::skip::SkipTracker;
use lanterna_core::media::sleep::{SleepAction, SleepTimer};

use crate::app::state::Inner;
use crate::controls::layout::WidgetId;
use crate::platform::power::{Power, SystemPower};

/// How often the clock of this feature runs while a file or a timer needs it.
const TICK: Duration = Duration::from_millis(250);

/// What the skip prompt shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SkipShown {
    Hidden,
    /// The button for a chapter of this kind.
    Offer(ChapterKind),
    /// The message and the undo button after an automatic skip.
    Undo(ChapterKind),
}

/// The countdown before suspend or shutdown, with its question on screen.
pub(crate) struct PowerCountdown {
    pub action: SleepAction,
    /// Clock reading (ms) at which the PC goes down.
    pub deadline_ms: u64,
    pub dialog: adw::AlertDialog,
    /// The application closed the question because the time ran out.
    pub forced: Rc<Cell<bool>>,
    pub expired: bool,
    /// The load that was open when the timer fired: only another load counts as the user being
    /// awake.
    pub loaded_at: Option<Instant>,
    /// The last whole second shown.
    pub shown_secs: u32,
}

/// The volume the sleep timer is fading, and the value to give back.
#[derive(Debug, Default)]
pub(crate) struct Fade {
    /// The user's own volume while it is faded.
    pub base: Option<f64>,
    /// The last volumes the fade asked for: a different volume is the user's own change.
    pub sent: Vec<f64>,
}

pub(crate) struct Series {
    pub skip: SkipTracker,
    pub next: NextEpisode,
    pub sleep: SleepTimer,
    pub power: Rc<dyn Power>,
    pub countdown: Option<PowerCountdown>,
    pub fade: Fade,
    pub skip_shown: SkipShown,
    /// Text of the skip prompt's second line as last shown.
    pub skip_message: Option<String>,
    /// What an automatic skip skipped, for the undo message.
    pub auto_kind: Option<ChapterKind>,
    /// The following episode of the open file, when the next file of the playlist is one.
    pub next_label: Option<String>,
    pub next_shown: bool,
    pub next_counting: bool,
    /// The next episode was asked for from this file: it is never asked for twice.
    pub next_started: bool,
    /// The sleep timer paused the file and the user has not resumed it.
    pub sleep_hold: SleepHold,
    /// Length and load of the open file, and whether it has a picture.
    pub duration: f64,
    pub loaded_at: Option<Instant>,
    pub video: bool,
    /// The clock, while something needs it.
    pub timer: Option<glib::SourceId>,
    /// The countdown fill is being redrawn every frame.
    pub animating: bool,
    /// Whole minutes left of the timer as the gear last showed them.
    pub shown_minutes: Option<u32>,
    /// The intro of the series in the open folder: the mark, the answers and the workers.
    pub intro: intro::IntroState,
}

impl Series {
    pub(crate) fn new() -> Self {
        Self::with_power(Rc::new(SystemPower::default()))
    }

    pub(crate) fn with_power(power: Rc<dyn Power>) -> Self {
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
            next_counting: false,
            next_started: false,
            sleep_hold: SleepHold::None,
            duration: 0.0,
            loaded_at: None,
            video: false,
            timer: None,
            animating: false,
            shown_minutes: None,
            intro: intro::IntroState::default(),
        }
    }
}

impl Default for Series {
    fn default() -> Self {
        Self::new()
    }
}

/// What one beat of the clock does with the prompts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TickPlan {
    /// Run the next-episode and skip ticks.
    Prompts,
    /// The sleep timer ran out in this beat: no tick may start a file; the prompts go.
    Sleeping,
    /// The prompts may not show: they wait and hide.
    Held,
}

/// Whether a load that reports `loaded` is another file than the one open when the countdown began
/// (`counting`); late events of the same load are not.
pub(crate) fn other_load(counting: Option<Instant>, loaded: Instant) -> bool {
    counting != Some(loaded)
}

/// The load a request (a skip seek, the next episode, a power countdown) was decided for, after the
/// same file reloaded as its Insta360 preview: a request for the load that is replaced follows it
/// to the new one, any other stays as it is. A file the user reopens by hand is another load and
/// reaches `series_loaded` instead.
pub(crate) fn follow_preview(
    decided_for: Option<Instant>,
    replaced: Option<Instant>,
    new: Instant,
) -> Option<Instant> {
    if decided_for == replaced {
        Some(new)
    } else {
        decided_for
    }
}

/// What the sleep timer's pause is doing to the next-episode countdown, the skips and the end of
/// the file. The pause is asynchronous, so from the moment the timer fires until the player says it
/// is paused the file still reads as playing: nothing may start a file then. Once paused, the hold
/// lasts until the user resumes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum SleepHold {
    #[default]
    None,
    /// The pause was asked for at this clock reading (ms) and is not reported yet.
    Pausing(u64),
    /// The file is paused by the sleep timer.
    Paused,
}

/// How long a pause request may stay unreported before the hold is dropped (the user resumed in the
/// meantime, or the file was already paused and resumed at once).
const PAUSE_REPORT_MS: u64 = 2000;

impl SleepHold {
    pub(crate) fn is_held(self) -> bool {
        self != Self::None
    }

    /// The hold after one beat: `paused` is what the player reports.
    pub(crate) fn advance(self, paused: bool, now_ms: u64) -> Self {
        match self {
            Self::None => Self::None,
            Self::Pausing(_) if paused => Self::Paused,
            Self::Pausing(since) if now_ms.saturating_sub(since) >= PAUSE_REPORT_MS => Self::None,
            Self::Pausing(since) => Self::Pausing(since),
            Self::Paused if paused => Self::Paused,
            Self::Paused => Self::None,
        }
    }
}

pub(crate) fn tick_plan(sleep_held: bool, prompts_allowed: bool) -> TickPlan {
    if sleep_held {
        TickPlan::Sleeping
    } else if prompts_allowed {
        TickPlan::Prompts
    } else {
        TickPlan::Held
    }
}

impl Inner {
    /// The clock of this feature, in milliseconds.
    pub(crate) fn series_now_ms(&self) -> u64 {
        self.s.borrow().epoch.elapsed().as_millis() as u64
    }

    /// A new file is open: its skippable chapters, the next-episode trigger and the following episode.
    pub(crate) fn series_loaded(self: &Rc<Self>, info: &lanterna_core::MediaInfo) {
        let video = MediaProfile::for_info(info).series;
        let segments = if video {
            skip_segments(&info.chapters, info.duration)
        } else {
            Vec::new()
        };
        let trigger = video
            .then(|| trigger_position(&segments, info.duration))
            .flatten();
        let mode = self.controller.settings().skip_intro;
        {
            let mut sr = self.series.borrow_mut();
            sr.skip = SkipTracker::new(segments, mode);
            sr.next = NextEpisode::new(trigger);
            sr.next_counting = false;
            sr.next_started = false;
            sr.sleep_hold = SleepHold::None;
            sr.auto_kind = None;
            sr.duration = info.duration;
            sr.loaded_at = Some(info.loaded_at);
            sr.video = video;
        }
        let awake = self
            .series
            .borrow()
            .countdown
            .as_ref()
            .is_some_and(|c| other_load(c.loaded_at, info.loaded_at));
        if awake {
            self.end_countdown_cancelled("another file was opened");
        }
        self.series_hide_prompts();
        self.intro_loaded();
        self.series_playlist_changed();
        self.series_ensure_timer();
    }

    /// The file went away (a failure, or nothing is open): no prompt, no chapters.
    pub(crate) fn series_closed(self: &Rc<Self>) {
        {
            let mut sr = self.series.borrow_mut();
            sr.skip = SkipTracker::default();
            sr.next = NextEpisode::new(None);
            sr.next_label = None;
            sr.next_counting = false;
            sr.next_started = false;
            sr.sleep_hold = SleepHold::None;
            sr.auto_kind = None;
            sr.loaded_at = None;
            sr.video = false;
        }
        self.intro_closed();
        // Whoever closes the file or whose file failed is awake.
        self.end_countdown_cancelled("the file was closed");
        // The file is gone: a fade in progress gives the volume back.
        self.restore_volume();
        self.series_hide_prompts();
    }

    /// The open Insta360 file reloaded as its LRV preview: the same file under a new load, which
    /// keeps its skips, its next episode and a power countdown.
    pub(crate) fn series_preview_loaded(self: &Rc<Self>, info: &lanterna_core::MediaInfo) {
        let mut sr = self.series.borrow_mut();
        let old = sr.loaded_at;
        sr.loaded_at = Some(info.loaded_at);
        if let Some(c) = sr.countdown.as_mut() {
            c.loaded_at = follow_preview(c.loaded_at, old, info.loaded_at);
        }
    }

    /// The playlist changed (a file opened, shuffle, repeat, rows added, removed or moved): is the
    /// next file the following episode of this one?
    pub(crate) fn series_playlist_changed(self: &Rc<Self>) {
        let following = self.following_episode();
        let shown = {
            let mut sr = self.series.borrow_mut();
            sr.next.set_candidate(following.is_some());
            sr.next_label = following;
            sr.next_shown
        };
        if shown {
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

    /// Whether the current file is the last one a step forward can reach.
    pub(crate) fn is_last_file(&self) -> bool {
        !lanterna_core::library::playlist::can_step(
            self.s.borrow().folder,
            true,
            lanterna_core::Repeat::Off,
        )
    }

    /// The row text of the next file when it is the following episode of the current one.
    pub(super) fn following_episode(&self) -> Option<String> {
        if !self.series.borrow().video {
            return None;
        }
        let list = self.controller.player()?.playlist()?;
        let next = list.items().get(list.index() + 1)?;
        let current = list.current()?;
        if !lanterna_core::library::series::follows(current, next) {
            return None;
        }
        lanterna_core::library::series::playlist_label(next)
    }

    /// Starts the clock when something needs it. It runs only while a skippable chapter, an armed
    /// next-episode button, a visible prompt or the sleep timer has work to do.
    pub(crate) fn series_ensure_timer(self: &Rc<Self>) {
        if self.series.borrow().timer.is_some() || !self.series_needs_timer() {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local(TICK, move || match weak.upgrade() {
            Some(inner) if inner.on_series_timer() => glib::ControlFlow::Continue,
            _ => glib::ControlFlow::Break,
        });
        self.series.borrow_mut().timer = Some(id);
    }

    fn series_needs_timer(&self) -> bool {
        let settings = self.controller.settings();
        let sr = self.series.borrow();
        let skipping = settings.skip_intro != lanterna_core::SkipMode::Never && !sr.skip.is_empty();
        let next = settings.auto_next_episode
            && sr.next.has_trigger()
            && sr.next.is_candidate()
            && !sr.next.is_cancelled();
        let shown = sr.skip_shown != SkipShown::Hidden || sr.next_shown;
        (self.s.borrow().wanted && (skipping || next || shown))
            || sr.sleep.is_active()
            || sr.countdown.is_some()
            || sr.fade.base.is_some()
    }

    /// Whether the prompts over the video may show now.
    pub(crate) fn series_prompts_allowed(&self) -> bool {
        let eof = self.controller.state().eof_reached;
        let s = self.s.borrow();
        s.wanted
            && s.loading == 0
            && s.profile.series
            && !crate::pip::is_pip()
            && !eof
            && !s.panel_open
            && !self.cast_active()
    }

    /// One beat of the clock. Returns whether it keeps running.
    fn on_series_timer(self: &Rc<Self>) -> bool {
        let now = self.series_now_ms();
        self.tick_sleep(now);
        let paused = self.controller.state().paused;
        let held = {
            let mut sr = self.series.borrow_mut();
            sr.sleep_hold = sr.sleep_hold.advance(paused, now);
            sr.sleep_hold.is_held()
        };
        let plan = tick_plan(held, self.series_prompts_allowed());
        if plan == TickPlan::Prompts {
            if !self.tick_next(now) {
                self.tick_skip(now);
            }
        } else if plan == TickPlan::Sleeping {
            // Pausing is asynchronous: until the player reports it, and while the sleep pause
            // lasts, no countdown or skip counts and the prompts stay away.
            {
                let mut sr = self.series.borrow_mut();
                sr.skip.hold(now);
                sr.next.hold(now);
            }
            self.series_hide_prompts();
        } else {
            // Hidden prompts do not use up the automatic skip or the countdown.
            {
                let mut sr = self.series.borrow_mut();
                sr.skip.hold(now);
                sr.next.hold(now);
            }
            self.series_hide_prompts();
        }
        if !self.series_needs_timer() {
            self.series.borrow_mut().timer = None;
            return false;
        }
        true
    }

    /// Removes both prompts.
    pub(crate) fn series_hide_prompts(self: &Rc<Self>) {
        {
            let mut sr = self.series.borrow_mut();
            sr.skip_shown = SkipShown::Hidden;
            sr.skip_message = None;
            sr.next_shown = false;
        }
        self.set_prompt(WidgetId::Skip, None);
        self.set_prompt(WidgetId::NextPlay, None);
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

    /// The skip mode or the next-episode setting changed: the clock may have work again, and a
    /// prompt that the new setting forbids goes.
    pub(crate) fn series_settings_changed(self: &Rc<Self>) {
        let now = self.series_now_ms();
        if self.series_prompts_allowed() && !self.tick_next(now) {
            self.tick_skip(now);
        }
        self.series_ensure_timer();
    }
}

#[cfg(test)]
mod tests;
