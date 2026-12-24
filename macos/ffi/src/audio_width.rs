//! The compact audio window of the Mac app, by the same rules as on Windows and Linux
//! (`core::common::audio_window`): the width remembered between launches and fitted to the screen, where
//! the cover and the texts sit, the height of the content and where the window goes.

use std::path::Path;

use lanterna_core::common::audio_window as core;
use lanterna_core::controls::Rect;

use crate::window_frames::GeoFrame;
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

/// The elements of the audio view: the block that holds them and, inside it, the cover and the text
/// lines, all with `y` growing downwards.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct AudioWindowLayout {
    pub bounds: LayoutRect,
    pub cover: LayoutRect,
    pub title: LayoutRect,
    pub details: Option<LayoutRect>,
    /// Full screen: the texts are centred under the cover.
    pub centered: bool,
}

/// Cover, title and details for a content area `width` x `height`.
#[uniffi::export]
pub fn audio_window_layout(
    width: f64,
    height: f64,
    compact: bool,
    details: bool,
) -> AudioWindowLayout {
    let layout = core::layout(width as f32, height as f32, compact, details);
    AudioWindowLayout {
        bounds: layout.bounds.into(),
        cover: layout.cover.into(),
        title: layout.title.into(),
        details: layout.details.map(Into::into),
        centered: layout.centered,
    }
}

/// Height of the content of the compact window, with the panel when it is open.
#[uniffi::export]
pub fn audio_content_height(panel: Option<u32>) -> u32 {
    core::content_height(panel)
}

/// The window frame `width` x `height` for a window now at `current`: the top left corner stays and it
/// is pushed back inside `area`. AppKit frames (`y` grows upwards), flipped here for the core rule.
#[uniffi::export]
pub fn place_audio_window(current: GeoFrame, width: f64, height: f64, area: GeoFrame) -> GeoFrame {
    let flip = |f: GeoFrame| {
        Rect::new(
            f.x as f32,
            -(f.y + f.height) as f32,
            f.width as f32,
            f.height as f32,
        )
    };
    let to = core::place(flip(current), (width as f32, height as f32), flip(area));
    GeoFrame {
        x: to.x.into(),
        y: (-to.bottom()).into(),
        width: to.w.into(),
        height: to.h.into(),
    }
}
