//! The arithmetic behind the volume, speed and percentage keys.

use super::{Key, Mods};
use crate::step_volume;

/// The speed `steps` quarters away from `current`, on a whole quarter and kept within 0.25 to 4.
pub fn step_speed(current: f64, steps: i32) -> f64 {
    let quarters = (current * 4.0).round() + f64::from(steps);
    (quarters / 4.0).clamp(0.25, 4.0)
}

/// The time a digit key jumps to: that tenth of a file of `duration` seconds.
pub fn percent_target(digit: u8, duration: f64) -> f64 {
    duration * f64::from(digit.min(9)) / 10.0
}

/// The control of the volume that has the keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeControl {
    /// The speaker button: the arrows step the volume.
    Mute,
    /// The slider: also Home, End and the page keys.
    Slider,
}

/// The page keys move the slider by this many percent.
const PAGE_STEP: u32 = 10;

/// The volume a key asks for while `focused` has the keyboard focus, and whether the key unmutes; `None`
/// when it is not a volume key there. The arrows move by `step` (`settings.volume_step`), like the volume
/// keys. Home and End jump once: a held key (`repeat`) does nothing more, so End does not run from 100 %
/// into the boost up to `max`.
pub fn volume_key(
    focused: VolumeControl,
    key: Key,
    mods: Mods,
    repeat: bool,
    current: f64,
    step: u32,
    max: f64,
) -> Option<(f64, bool)> {
    if mods != Mods::default() {
        return None;
    }
    let slider = focused == VolumeControl::Slider;
    match key {
        Key::Home | Key::End if slider && repeat => None,
        Key::Home if slider => Some((0.0, false)),
        Key::End if slider => {
            let target = if current < 100.0 { 100.0_f64 } else { max }.min(max);
            Some((target, target > 0.0))
        }
        Key::PageUp if slider => Some((step_volume(current, 1, PAGE_STEP, max), true)),
        Key::PageDown if slider => Some((step_volume(current, -1, PAGE_STEP, max), false)),
        Key::Left | Key::Down => Some((step_volume(current, -1, step, max), false)),
        Key::Right | Key::Up => Some((step_volume(current, 1, step, max), true)),
        _ => None,
    }
}

/// What a turn of the wheel does when no panel takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelTarget {
    /// Zooms the 360 view.
    Zoom,
    /// Zooms a flat picture at the pointer.
    ImageZoom,
    /// Zooms a 3D model at the pointer.
    Model,
    /// Steps the volume.
    Volume,
}

/// Where a wheel turn goes. On a 360 view it zooms, except over the speaker button and the volume slider, where
/// it stays the volume unless the `primary` modifier is held. On a flat picture (`image_zoom`) it zooms at the
/// pointer, with or without the modifier, and on a 3D model always. On flat video it is the volume.
pub fn wheel_target(
    model: bool,
    is_360: bool,
    image_zoom: bool,
    primary: bool,
    over_volume_control: bool,
) -> WheelTarget {
    if model {
        WheelTarget::Model
    } else if is_360 && (primary || !over_volume_control) {
        WheelTarget::Zoom
    } else if image_zoom && !is_360 {
        WheelTarget::ImageZoom
    } else {
        WheelTarget::Volume
    }
}
