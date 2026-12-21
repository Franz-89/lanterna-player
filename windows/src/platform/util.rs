//! Windows helpers for the player.

use windows::Win32::Foundation::{LPARAM, WPARAM};

pub use lanterna_kit::util::{
    Rect, fmt_bar_time, fmt_time, interface_language, os_languages, wide,
};

/// AppUserModelID shared by the process (taskbar grouping, "now playing" name) and the installer's
/// Start menu shortcut (formerly in the Inno Setup script).
pub const APP_USER_MODEL_ID: &str = "Lanterna.Player";

/// The user's first preferred UI language (`it-IT`), falling back to the regional format locale.
/// `None` when Windows reports nothing.
pub fn os_language() -> Option<String> {
    use windows::Win32::Globalization::GetUserDefaultLocaleName;
    if let Some(first) = os_languages().into_iter().next() {
        return Some(first);
    }
    let mut name = [0u16; 85];
    // SAFETY: plain call into a buffer of LOCALE_NAME_MAX_LENGTH units.
    let n = unsafe { GetUserDefaultLocaleName(&mut name) };
    (n > 1).then(|| String::from_utf16_lossy(&name[..n as usize - 1]))
}

pub fn loword(v: isize) -> i32 {
    (v & 0xFFFF) as u16 as i16 as i32
}

pub fn hiword(v: isize) -> i32 {
    ((v >> 16) & 0xFFFF) as u16 as i16 as i32
}

/// Signed client coordinates packed in an `LPARAM` of a mouse message.
pub fn point_of(lp: LPARAM) -> (i32, i32) {
    (loword(lp.0), hiword(lp.0))
}

/// High word of a `WPARAM` as a signed value (wheel delta).
pub fn wheel_delta(wp: WPARAM) -> i32 {
    ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as i32
}

/// Number of wheel units in one notch (`WHEEL_DELTA`).
pub const WHEEL_NOTCH: i32 = 120;

/// Collects the wheel deltas that are smaller than a notch, as a precision touchpad or a free-spinning wheel
/// sends them, and hands out whole notches. A change of direction drops what was collected.
#[derive(Debug, Default, Clone, Copy)]
pub struct WheelRest(i32);

impl WheelRest {
    /// Adds a wheel report and returns the whole notches now complete (positive up, negative down).
    pub fn push(&mut self, delta: i32) -> i32 {
        if delta == 0 {
            return 0;
        }
        if self.0 != 0 && (self.0 < 0) != (delta < 0) {
            self.0 = 0;
        }
        self.0 += delta;
        let notches = self.0 / WHEEL_NOTCH;
        self.0 -= notches * WHEEL_NOTCH;
        notches
    }
}

#[cfg(test)]
mod tests;
