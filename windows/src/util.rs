//! Windows helpers for the player.

use windows::Win32::Foundation::{LPARAM, WPARAM};

pub use lanterna_kit::util::{Rect, fmt_time, interface_language, os_languages, wide};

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks_signed_words() {
        let lp = LPARAM(((-5i16 as u16 as isize) << 16) | (300 & 0xFFFF));
        assert_eq!(point_of(lp), (300, -5));
        assert_eq!(wheel_delta(WPARAM((-120i16 as u16 as usize) << 16)), -120);
        assert_eq!(wheel_delta(WPARAM(120usize << 16)), 120);
    }
}
