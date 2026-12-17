//! Small helpers shared by the modules: wide strings, time formatting, geometry.

use windows::Win32::Foundation::{LPARAM, WPARAM};

/// AppUserModelID shared by the process (taskbar grouping, "now playing" name) and the installer's
/// Start menu shortcut (`installer/lanterna.iss`).
pub const APP_USER_MODEL_ID: &str = "Lanterna.Player";

/// UTF-16 copy of `s` without a terminating NUL (for DirectWrite / Direct2D text calls).
pub fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// NUL-terminated UTF-16 copy of `s` (for Win32 calls taking `PCWSTR`).
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The user's preferred UI languages in order (`["it-IT", "en-US"]`). Empty when Windows
/// reports nothing.
pub fn os_languages() -> Vec<String> {
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let mut count = 0u32;
    let mut len = 0u32;
    // SAFETY: the first call only asks for the buffer size.
    let sized = unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len) }.is_ok();
    if sized && len > 1 {
        let mut buf = vec![0u16; len as usize];
        // SAFETY: `buf` holds `len` units as reported by the first call.
        if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(windows::core::PWSTR(buf.as_mut_ptr())), &mut len) }.is_ok() {
            // A double-NUL-terminated list of NUL-terminated names.
            return buf.split(|u| *u == 0).take_while(|f| !f.is_empty()).map(String::from_utf16_lossy).collect();
        }
    }
    Vec::new()
}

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

/// Reads `HKCU\Software\Lanterna\Language` (REG_SZ, written by the installer). `None` if missing,
/// empty or unreadable.
pub fn read_registry_language() -> Option<String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::w;
    let mut buf = [0u16; 64];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: reading a string value from HKCU into a stack buffer whose byte size is passed along.
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Lanterna"),
            w!("Language"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if err != ERROR_SUCCESS {
        return None;
    }
    let units = (size as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..units]);
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Resolves the preferred interface language using the current Windows settings.
pub fn interface_language(setting: Option<&str>) -> (crate::strings::Lang, crate::strings::LanguageSource) {
    crate::strings::choose_language(setting, read_registry_language().as_deref(), &os_languages())
}

/// `mm:ss`, or `h:mm:ss` from one hour on. Negative and non-finite values show as zero.
pub fn fmt_time(secs: f64) -> String {
    let t = if secs.is_finite() && secs > 0.0 { secs as u64 } else { 0 };
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60)
    } else {
        format!("{:02}:{:02}", t / 60, t % 60)
    }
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

/// Rectangle in device-independent pixels (or pixels, depending on the caller).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
    pub fn inflate(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.x - dx, self.y - dy, self.w + 2.0 * dx, self.h + 2.0 * dy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_times() {
        assert_eq!(fmt_time(0.0), "00:00");
        assert_eq!(fmt_time(59.9), "00:59");
        assert_eq!(fmt_time(61.0), "01:01");
        assert_eq!(fmt_time(3600.0), "1:00:00");
        assert_eq!(fmt_time(3725.4), "1:02:05");
        assert_eq!(fmt_time(-5.0), "00:00");
        assert_eq!(fmt_time(f64::NAN), "00:00");
    }

    #[test]
    fn unpacks_signed_words() {
        let lp = LPARAM(((-5i16 as u16 as isize) << 16) | (300 & 0xFFFF));
        assert_eq!(point_of(lp), (300, -5));
        assert_eq!(wheel_delta(WPARAM((-120i16 as u16 as usize) << 16)), -120);
        assert_eq!(wheel_delta(WPARAM(120usize << 16)), 120);
    }

    #[test]
    fn rect_geometry() {
        let r = Rect::new(10.0, 20.0, 30.0, 40.0);
        assert!(r.contains(10.0, 20.0) && !r.contains(40.0, 20.0));
        assert_eq!(r.center(), (25.0, 40.0));
        assert_eq!(r.inflate(2.0, 3.0), Rect::new(8.0, 17.0, 34.0, 46.0));
    }

    #[test]
    fn wide_strings_end_with_nul() {
        assert_eq!(wide("ab"), vec![97, 98, 0]);
        assert_eq!(utf16("é"), vec![0xE9]);
    }
}
