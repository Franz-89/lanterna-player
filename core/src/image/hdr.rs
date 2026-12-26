//! HDR photos: a JPEG or a HEIC that holds a second, small picture (the gain map) saying how much
//! brighter each pixel is on an HDR screen. Neither mpv nor FFmpeg applies it; core does, on the
//! CPU, only when the host says the screen shows HDR, and the rendering takes the place of the
//! picture once it is made (see `engine/player/hdr.rs`).

use std::path::PathBuf;

mod apply;
mod colour;
pub(crate) use colour::join_profile;
mod find;
mod mpf;
mod params;
#[cfg(test)]
mod tests;

pub(crate) use apply::{Decoder, render};
pub use find::{find_gain_map, has_other_pictures};
pub(crate) use find::{find_gain_map_in, has_other_pictures_in};
pub use params::{GainForm, GainMapParams};

/// The screen the picture is shown on, as the host measured it. Values are rounded to
/// [`HdrScreen::STEP_WHITE`] and [`HdrScreen::STEP_PEAK`] nits so that a slider that moves a little
/// does not make the picture again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HdrScreen {
    /// The luminance SDR white (the paper white of the desktop) is shown at.
    pub white_nits: f64,
    /// The luminance the screen can reach for a small bright area.
    pub peak_nits: f64,
}

impl HdrScreen {
    pub const STEP_WHITE: f64 = 10.0;
    pub const STEP_PEAK: f64 = 100.0;
    /// Below this ratio of peak to white the screen has no room for HDR.
    pub const MIN_HEADROOM: f64 = 1.1;
    /// What the numbers of a real screen stay within.
    const WHITE_RANGE: (f64, f64) = (20.0, 1000.0);
    const PEAK_MAX: f64 = 10_000.0;

    /// The screen a host measured, rounded; `None` when it has no room for HDR or the numbers make
    /// no sense.
    pub fn new(white_nits: f64, peak_nits: f64) -> Option<Self> {
        if !white_nits.is_finite()
            || !peak_nits.is_finite()
            || peak_nits < white_nits * Self::MIN_HEADROOM
        {
            return None;
        }
        let white = (white_nits / Self::STEP_WHITE).round() * Self::STEP_WHITE;
        let peak = ((peak_nits / Self::STEP_PEAK).round() * Self::STEP_PEAK).min(Self::PEAK_MAX);
        let screen = Self {
            white_nits: white,
            peak_nits: peak,
        };
        let (low, high) = Self::WHITE_RANGE;
        (low..=high).contains(&white).then_some(screen)
    }

    /// How many times brighter than white the screen goes.
    pub fn headroom(&self) -> f64 {
        self.peak_nits / self.white_nits
    }
}

/// Where the gain map is in the photo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapPlace {
    /// A JPEG inside the JPEG of the photo.
    Jpeg { offset: u64, len: u64 },
    /// An auxiliary picture of a HEIC: its item and its stored size. `coded` is false for one that
    /// is itself put together from tiles.
    Heif {
        item: u32,
        size: (u32, u32),
        coded: bool,
    },
}

/// The gain map of a photo and what it is applied with.
#[derive(Debug, Clone, PartialEq)]
pub struct GainMapSource {
    /// The photo (the base picture is its first JPEG, or the main item of a HEIC).
    pub path: PathBuf,
    pub place: MapPlace,
    pub params: GainMapParams,
    /// Linear RGB of the base picture to linear BT.2020.
    pub to_bt2020: [[f32; 3]; 3],
}
