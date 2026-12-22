//! The width of the compact audio window, remembered between launches and fitted to the screen by
//! the same rules as on Windows and Linux (`core::common::audio_window`).

use std::path::Path;

use lanterna_core::common::audio_window as core;

use crate::*;

/// The remembered width in `dir`, raised to `min` when smaller; `None` when missing or not a number.
#[uniffi::export]
pub fn load_audio_window_width(dir: String, min: u32) -> Option<u32> {
    core::load_width(Path::new(&dir), min)
}

/// Remembers the width in `dir`, through a file that is replaced in one step.
#[uniffi::export]
pub fn save_audio_window_width(dir: String, width: u32) -> Res<()> {
    Ok(core::save_width(Path::new(&dir), width)?)
}

/// The width the audio window opens with: `remembered` or `default_width`, never wider than `max` (the
/// screen) and never under `min`.
#[uniffi::export]
pub fn fit_audio_window_width(
    remembered: Option<u32>,
    default_width: u32,
    min: u32,
    max: Option<u32>,
) -> u32 {
    core::fit_width(remembered, default_width, min, max)
}
