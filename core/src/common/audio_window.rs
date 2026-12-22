//! The width of the compact audio window, kept between launches in a file of its own next to the
//! settings, and the rule that fits it to the screen. Every app asks here; the minimum and the
//! default are the app's own theme values (device-independent pixels or points).

use std::path::Path;

use super::util::write_atomic;
use crate::error::Result;

const FILE: &str = "audio-width";

/// The remembered width, raised to `min` when it is smaller; `None` when the file is missing or
/// not a number.
pub fn load_width(dir: &Path, min: u32) -> Option<u32> {
    std::fs::read_to_string(dir.join(FILE))
        .ok()?
        .trim()
        .parse::<u32>()
        .ok()
        .map(|w| w.max(min))
}

/// Remembers the width. Written atomically: two quick saves never leave a half-written number.
pub fn save_width(dir: &Path, width: u32) -> Result<()> {
    write_atomic(&dir.join(FILE), width.to_string().as_bytes())
}

/// The width the compact window opens with: the remembered one, or `default`, never wider than
/// `max` (the screen, when known) and never under `min`.
pub fn fit_width(remembered: Option<u32>, default: u32, min: u32, max: Option<u32>) -> u32 {
    remembered
        .unwrap_or(default)
        .min(max.unwrap_or(u32::MAX))
        .max(min)
}

#[cfg(test)]
mod tests;
