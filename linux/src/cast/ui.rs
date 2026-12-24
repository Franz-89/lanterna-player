//! TV casting on the window side: the list of TVs, starting and stopping, and the cast mode in
//! which the window is a remote control. The cast mode is the core's `cast::session::Cast`: what happens
//! here goes in as calls and inputs, and `carry_out` does what it asks. The transport commands branch here: `cast_command` (keys, wheel, bar buttons),
//! `cast_seek_to` and `cast_set_volume` (sliders), `cast_media_key` (media keys), and the track
//! changes.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::cast::CastPrefs;
use lanterna_core::cast::machine::{Notice, Phase};
use lanterna_core::cast::session::{
    CastEvent, Here, Input, Left, Local, LocalPlayer, Message, Outcome, Request, Resume, STOP_WAIT,
    View,
};

use crate::app::state::{Inner, alive};
use crate::cast::{self, MediaKey, SleepGuard, message_text};
use crate::controls::layout::WidgetId;
use crate::i18n;
use crate::i18n::Key;
use crate::input::Command;
use crate::menus::{CastDeviceItem, CastMenu, SubStyleMenu};
use crate::{theme, window};

mod bar;
mod commands;
mod search;
mod session;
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
/// How long closing waits for the TV when the session ends, instead of `STOP_WAIT`: the cleanup deadline (3 s) is already running.
const SESSION_END_WAIT: Duration = Duration::from_millis(1000);

impl Inner {
    /// Connects the cast mode to the main loop: the events of the worker threads, the media keys
    /// and the periodic search. Call once, on the main thread.
    pub(crate) fn install_cast(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        cast::set_handler({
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
        self.cast.borrow().mode.is_casting()
    }

    /// The cast button is shown: a TV is known and a local file is loaded. A network address is
    /// not offered: the cast sender serves files from this PC and would only pause the playback
    /// before failing.
    fn cast_available(&self) -> bool {
        self.s.borrow().wanted && !self.cast.borrow().mode.tvs.is_empty() && !self.playing_address()
    }

    /// What plays is an HTTP or HTTPS address.
    pub(crate) fn playing_address(&self) -> bool {
        self.controller
            .media()
            .is_some_and(|m| lanterna_core::media::address::parse(&m.path).is_ok())
    }

    /// Duration the bar shows: the TV's while casting.
    pub(crate) fn view_duration(&self) -> f64 {
        self.cast_view()
            .and_then(|v| v.duration)
            .unwrap_or_else(|| self.controller.state().duration)
    }

    /// A command of the user has an effect: always here, on a TV only while it is connected.
    pub(crate) fn commands_work(&self) -> bool {
        let c = self.cast.borrow();
        !c.mode.is_casting() || c.mode.takes_commands()
    }

    fn cast_view(&self) -> Option<View> {
        self.cast.borrow().mode.view()
    }

    /// What the bar shows of the TV while casting: position, pause state, volume and mute.
    pub(crate) fn cast_bar_overrides(&self) -> Option<CastBar> {
        self.cast_view().map(|v| CastBar {
            position: v.position,
            duration: v.duration,
            paused: v.phase == Phase::Paused,
            volume: v.volume,
            muted: v.muted,
        })
    }

    pub(crate) fn cast_bar_flags(&self) -> (bool, bool) {
        (self.cast_available(), self.cast_active())
    }

    pub(crate) fn osd_key(self: &Rc<Self>, key: Key, hold: Duration) {
        self.osd(move || i18n::text(key).to_owned(), hold);
    }
}
