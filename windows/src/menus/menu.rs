//! The context menu: the entries of the core ([`lanterna_core::menu`]) in the words of the interface, and the
//! native popup that shows them. A native menu gives keyboard navigation, mnemonics and accessibility for
//! free; it is switched to the dark theme through the documented-in-practice `uxtheme` ordinals.

use crate::input::text_of;
use crate::strings;
use lanterna_core::Repeat;
use lanterna_core::input::{Chord, Platform};
use lanterna_core::menu as core;

mod popup;

pub use core::{
    Action, Aspect, AudioDevice, CastDeviceItem, CastMenu, ChapterItem, Entry, IntroMenu,
    MenuFacts, MenuState, RecentItem, SecondaryMenu, SleepMenu, SpeechMenu, SpeechRun,
    SubStyleMenu, SyncMenu, TrackItem, TranslateMenu, TranslateRun,
};
pub use popup::*;

/// The entries of the context menu for `s`, in display order.
pub fn build(s: &MenuState) -> Vec<Entry> {
    core::context_menu(s, Platform::Windows, &text_of)
}

/// The entries of the list of TVs.
pub fn build_cast(c: &CastMenu) -> Vec<Entry> {
    core::cast_menu(c, Platform::Windows, &text_of)
}

/// The languages the speech can be in.
pub fn build_spoken_languages(chosen: Option<&str>) -> Vec<Entry> {
    core::spoken_language_menu(chosen, Platform::Windows, &text_of)
}

/// The languages of the "Translate…" button of the transcript panel.
pub fn build_transcript_languages(target: &str, audio: Option<&str>) -> Vec<Entry> {
    core::transcript_language_menu(&text_of, target, audio)
}

/// The text of an entry, with what follows the label at the right edge: a detail, or the keys that do the same.
pub(crate) fn entry_text(label: &str, detail: Option<&str>, keys: &[Chord]) -> String {
    let keys: Vec<String> = keys
        .iter()
        .map(|chord| chord.label(Platform::Windows, &text_of))
        .collect();
    match detail {
        Some(detail) => strings::menu_shortcut(label, detail),
        None if keys.is_empty() => label.to_string(),
        None => strings::menu_shortcut(label, &keys.join(" / ")),
    }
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
