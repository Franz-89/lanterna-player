//! The menus: the entries of the core ([`lanterna_core::menu`]) in the words of the interface, and the GTK
//! menus that show them (`ui`).

use crate::input::text_of;
use lanterna_core::Repeat;
use lanterna_core::input::Platform;
use lanterna_core::menu as core;

mod model;

pub(crate) use core::{
    Action, Aspect, AudioDevice, CastDeviceItem, CastMenu, ChapterItem, Entry, IntroMenu,
    MenuFacts, MenuState, RecentItem, SUBTITLE_SIZES, SecondaryMenu, SleepMenu, SpeechMenu,
    SpeechRun, SubStyleMenu, SyncMenu, TrackItem, TranslateMenu, TranslateRun,
};
pub(crate) use model::*;

/// The entries of the menu for `s`, in display order.
pub fn build(s: &MenuState) -> Vec<Entry> {
    core::context_menu(s, Platform::Linux, &text_of)
}

/// The entries of the list of TVs.
pub fn build_cast(c: &CastMenu) -> Vec<Entry> {
    core::cast_menu(c, Platform::Linux, &text_of)
}

pub fn aspect_label(aspect: Aspect) -> &'static str {
    text_of(aspect.label_id())
}

pub fn repeat_label(repeat: Repeat) -> &'static str {
    core::REPEAT_MODES
        .iter()
        .find(|(mode, _)| *mode == repeat)
        .map_or("", |(_, id)| text_of(id))
}

/// Milliseconds of a delay in seconds.
pub fn delay_millis(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

#[cfg(test)]
mod tests;
pub(crate) mod ui;
