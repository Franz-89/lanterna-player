//! TV casting on the window side: the list of TVs, starting and stopping, and the cast mode in
//! which the window is a remote control. The network work runs on worker threads (`cast.rs`) and
//! reports through [`cast::Events`]; the decisions about what the TV's reports mean are in
//! `cast::Machine`. The transport commands branch here: `cast_command` (keys, wheel, bar buttons),
//! `cast_seek_to` and `cast_set_volume` (sliders), `cast_media_key` (media keys), and the track
//! changes.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::cast::CastPrefs;

use crate::app::state::{Inner, alive};
use crate::cast::{
    self, Active, CastEvent, CastJob, Effect, Failure, Leave, Machine, MediaKey, Notice, Phase,
    SleepGuard, notice_key,
};
use crate::controls::layout::WidgetId;
use crate::controls::notice::Severity;
use crate::i18n;
use crate::i18n::Key;
use crate::input::{self, Command};
use crate::menus::{CastDeviceItem, CastMenu, SubStyleMenu};
use crate::{theme, window};

mod bar;
mod commands;
mod events;
mod search;
mod start;
mod stop;
pub(crate) use bar::CastBar;

/// First search after the start of the application.
const FIRST_SEARCH: Duration = Duration::from_secs(3);
/// Searches while not casting.
const SEARCH_EVERY: Duration = Duration::from_secs(5 * 60);
/// Hints and stop detection.
const TICK: Duration = Duration::from_secs(1);
/// Opening the cast button's list searches again when the last search is older than this.
const BUTTON_SEARCH_AGE: Duration = Duration::from_secs(10);
/// Same for the menus.
const MENU_SEARCH_AGE: Duration = Duration::from_secs(60);
/// A track change casts again after this quiet time (several quick changes make one load).
const RECAST_DEBOUNCE: Duration = Duration::from_millis(400);
/// Closing the application waits this long for the TV to be stopped.
const EXIT_WAIT: Duration = Duration::from_millis(3200);
/// The same wait when the session ends: the cleanup deadline (3 s) is already running.
const SESSION_END_WAIT: Duration = Duration::from_millis(1000);

/// What happens to the local playback when the cast ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Resume {
    /// Continue playing from this position (the user stopped the cast).
    Play(f64),
    /// Wait there, paused (the cast ended by itself).
    Pause(f64),
    /// Go back to the local state from before the cast: paused or playing as it was, where it is
    /// (the cast never started, or another file is being opened).
    Restore,
}

impl Inner {
    /// Connects the cast mode to the main loop: the events of the worker threads, the media keys
    /// and the periodic search. Call once, on the main thread.
    pub(crate) fn install_cast(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        cast::set_sink({
            let weak = weak.clone();
            move |event| alive(&weak, |i| i.on_cast_event(event))
        });
        cast::set_remote(move |key| {
            let mut taken = false;
            alive(&weak, |i| taken = i.cast_media_key(key));
            taken
        });
        // Not in `--measure` runs: no network traffic while the start-up is timed.
        if self.controller.persists() {
            self.schedule_cast_search(FIRST_SEARCH);
        }
    }

    pub(crate) fn cast_active(&self) -> bool {
        self.cast.borrow().active.is_some()
    }

    /// The cast button is shown: a TV is known and a local file is loaded. A network address is
    /// not offered: the cast sender serves files from this PC and would only pause the playback
    /// before failing.
    fn cast_available(&self) -> bool {
        self.s.borrow().wanted && !self.cast.borrow().devices.is_empty() && !self.playing_address()
    }

    /// What plays is an HTTP or HTTPS address.
    pub(crate) fn playing_address(&self) -> bool {
        self.controller
            .media()
            .is_some_and(|m| lanterna_core::media::address::parse(&m.path).is_ok())
    }

    /// Duration the bar shows: the TV's while casting.
    pub(crate) fn view_duration(&self) -> f64 {
        self.cast
            .borrow()
            .active
            .as_ref()
            .and_then(|a| a.machine.duration())
            .unwrap_or_else(|| self.controller.state().duration)
    }

    /// What the bar shows of the TV while casting: position, pause state, volume and mute.
    pub(crate) fn cast_bar_overrides(&self) -> Option<CastBar> {
        let c = self.cast.borrow();
        let a = c.active.as_ref()?;
        Some(CastBar {
            position: a.machine.position(),
            duration: a.machine.duration(),
            paused: a.machine.phase() == Phase::Paused,
            volume: a.volume,
            muted: a.muted_from.is_some(),
        })
    }

    pub(crate) fn cast_bar_flags(&self) -> (bool, bool) {
        (self.cast_available(), self.cast_active())
    }

    pub(crate) fn osd_key(self: &Rc<Self>, key: Key, hold: Duration) {
        self.osd(move || i18n::text(key).to_owned(), hold);
    }

    /// Runs `f` on the running session `id`, if it is the current one.
    fn with_cast<R>(&self, id: u64, f: impl FnOnce(&mut Active) -> R) -> Option<R> {
        self.cast
            .borrow_mut()
            .active
            .as_mut()
            .filter(|a| a.id == id)
            .map(f)
    }
}
