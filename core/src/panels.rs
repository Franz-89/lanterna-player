//! The panels over the video as models: what they list, where every part sits, what is under the pointer, how the
//! keyboard walks through them and how they scroll. One module for each panel ([`about`], [`shortcuts`],
//! [`playlist`], [`gear`], [`convert`]); [`settings`] is also the model of the panels that list rows, whose rows come from
//! [`statistics`], [`image_info`] and [`remote`]. [`transcript`] is the panel under the compact audio player.
//!
//! Everything is in panel coordinates (origin at the top left, device-independent pixels) and nothing here draws or
//! knows a toolkit: the apps hand over the texts and the widths of the texts, paint the models and act on the
//! outcomes.

use crate::controls::Rect;
use crate::theme::{SETTINGS_HEADER_H, SETTINGS_PAD, SETTINGS_W};

pub mod about;
pub mod convert;
pub mod gear;
pub mod image_info;
pub mod photo_edit;
pub mod playlist;
pub mod remote;
mod scroll;
pub mod settings;
pub mod shortcuts;
pub mod statistics;
mod text;
pub mod transcript;

pub use scroll::{Scroll, WHEEL_STEP, clamp_scroll, scroll_key_offset, scroll_thumb};
pub use text::{SANDBOXED_ID, failure_id, loss_id, text_ids};

/// Gives the text of a catalog entry by its name, in the interface language of the moment.
pub type TextOf = fn(&'static str) -> &'static str;

/// Space kept free under what scrolls in a panel.
pub const BOTTOM_GAP: f32 = 8.0;

/// Keys the side panels react to, apart from the ones that scroll ([`Scroll`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKey {
    Left,
    Right,
    Up,
    Down,
    Tab { backwards: bool },
    Activate,
}

/// The close button in the top right corner of a panel `width` wide, kept inside a panel narrower than itself.
pub fn close_rect(width: f32) -> Rect {
    Rect::new((width - SETTINGS_PAD - 36.0).max(0.0), 18.0, 36.0, 36.0)
}

/// Width of the content of the panels as wide as the settings.
pub const fn inner_width() -> f32 {
    SETTINGS_W - 2.0 * SETTINGS_PAD
}

/// Height of the area below the header in which the content of a panel `height` tall scrolls.
pub fn viewport_height(height: f32) -> f32 {
    (height - SETTINGS_HEADER_H - BOTTOM_GAP).max(0.0)
}

/// True for a height (`y`) at which the scrolled content of a panel `height` tall takes the pointer.
fn in_viewport(y: f32, height: f32) -> bool {
    y >= SETTINGS_HEADER_H && y < height - BOTTOM_GAP
}

/// True when a scrolled rectangle shows at least partly under the header of a panel `height` tall.
fn shows(r: Rect, height: f32) -> bool {
    r.bottom() > SETTINGS_HEADER_H && r.y < height - BOTTOM_GAP
}

/// The stop `delta` places after `from`, round the ends. `from` counts as the first when it is not a stop.
fn step_stop<T: Copy + PartialEq>(stops: &[T], from: T, delta: i32) -> Option<T> {
    let at = stops.iter().position(|s| *s == from).unwrap_or(0) as i32;
    let n = i32::try_from(stops.len()).ok().filter(|n| *n > 0)?;
    stops.get((at + delta).rem_euclid(n) as usize).copied()
}

#[cfg(test)]
mod tests;
