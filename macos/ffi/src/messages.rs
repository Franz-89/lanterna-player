//! The interface texts that carry values (speeds, times, track and chapter labels, delays), for Swift.
//! The rules live in `lanterna_core::common::messages`; the words come from the texts the app handed to
//! [`set_interface_texts`], so a language change shows at once wherever the text is asked for again.

use lanterna_core::common::messages as core;

use crate::strings::{set_texts, word};

/// Hands over the interface texts (key name of the translation files to text, in the current language).
/// Call it at launch and whenever the interface language changes.
#[uniffi::export]
pub fn set_interface_texts(texts: std::collections::HashMap<String, String>) {
    set_texts(texts);
}

/// The key names of the translation files that the message rules below need.
#[uniffi::export]
pub fn message_word_ids() -> Vec<String> {
    core::Word::ALL.iter().map(|w| w.id().to_string()).collect()
}

/// "Speed 0.75×", with the decimal separator of the interface language.
#[uniffi::export]
pub fn speed_text(factor: f64) -> String {
    core::speed(&word, factor)
}

/// A speed in a menu: the word for normal at 1, else "0,75×".
#[uniffi::export]
pub fn speed_label_text(factor: f64) -> String {
    core::speed_label(&word, factor)
}

/// The volume in whole percent.
#[uniffi::export]
pub fn volume_text(percent: f64) -> String {
    core::volume(&word, percent)
}

/// A value of the volume step row.
#[uniffi::export]
pub fn volume_step_text(percent: u32) -> String {
    core::volume_step(&word, percent)
}

/// A value of the seek step and slideshow interval rows.
#[uniffi::export]
pub fn seek_step_text(seconds: u32) -> String {
    core::seek_step(&word, seconds)
}

/// "+5 s" or "−10 s".
#[uniffi::export]
pub fn seek_offset_text(secs: f64) -> String {
    core::seek_offset(&word, secs)
}

/// The OSD of the digit keys: a share of the file and its time.
#[uniffi::export]
pub fn seek_percent_text(percent: u8, time: String) -> String {
    core::seek_percent(&word, percent, &time)
}

/// "Chapter 3" or "Chapter 3: Name".
#[uniffi::export]
pub fn chapter_text(index: u32, title: String) -> String {
    core::chapter(&word, index as usize, &title)
}

/// The field of view of a 360 video.
#[uniffi::export]
pub fn field_of_view_text(degrees: u32) -> String {
    core::field_of_view(&word, degrees)
}

/// What the compass of a 360 video says: heading and field of view.
#[uniffi::export]
pub fn compass_help_text(heading: u32, fov: u32) -> String {
    core::compass_help(&word, heading, fov)
}

/// The OSD of a subtitle track choice.
#[uniffi::export]
pub fn subtitle_track_text(label: String) -> String {
    core::subtitle_track(&word, &label)
}

/// The OSD of an audio track choice.
#[uniffi::export]
pub fn audio_track_text(label: String) -> String {
    core::audio_track(&word, &label)
}

/// The OSD of an aspect ratio choice.
#[uniffi::export]
pub fn aspect_ratio_text(label: String) -> String {
    core::aspect_ratio(&word, &label)
}

/// Name of an ISO 639-1/639-2 language code in the interface language, when known.
#[uniffi::export]
pub fn language_name_text(code: String) -> Option<String> {
    core::language_name(&word, &code).map(str::to_string)
}

/// Label of a track: its language name (with the title when it adds something), else the title, else "Track N".
#[uniffi::export]
pub fn track_label_text(title: Option<String>, lang: Option<String>, id: i64) -> String {
    core::track_label(&word, title.as_deref(), lang.as_deref(), id)
}

/// A signed delay with the millisecond unit: "+300 ms", "−50 ms".
#[uniffi::export]
pub fn delay_text(ms: i64) -> String {
    core::delay_ms(&word, ms)
}

/// "Resumed from 01:05".
#[uniffi::export]
pub fn resume_text(secs: f64) -> String {
    core::resume(&word, secs)
}

/// The remaining time with a minus sign: "−1:30".
#[uniffi::export]
pub fn remaining_time_text(secs: f64) -> String {
    core::remaining_time(&word, secs)
}

/// The window title of an audio file with its artist, or `None` without one.
#[uniffi::export]
pub fn audio_window_title_text(title: String, artist: Option<String>) -> Option<String> {
    core::audio_window_title(&word, &title, artist.as_deref())
}

/// The line under the title of an audio file.
#[uniffi::export]
pub fn audio_details_text(artist: Option<String>, album: Option<String>) -> String {
    core::audio_details(&word, artist.as_deref(), album.as_deref())
}

/// "Needs N GB" for a model that wants `gib` of graphics memory.
#[uniffi::export]
pub fn needs_memory_text(gib: f32) -> String {
    lanterna_core::speech::texts::needs_gpu_reason(&word, gib)
}

/// `format_clock_compact`: `m:ss`, or `h:mm:ss` from one hour on.
#[uniffi::export]
pub fn clock_text(seconds: f64) -> String {
    lanterna_core::common::time_format::format_clock_compact(seconds)
}

#[cfg(test)]
mod tests;
