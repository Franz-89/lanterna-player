//! UTF-16 strings, language preferences, time formatting and geometry.

pub use crate::i18n::language::{interface_language, os_languages, read_registry_language};

/// UTF-16 copy of `s` without a terminating NUL (for DirectWrite / Direct2D text calls).
pub fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// NUL-terminated UTF-16 copy of `s` (for Win32 calls taking `PCWSTR`).
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// `mm:ss`, or `h:mm:ss` from one hour on. Negative and non-finite values show as zero.
pub use lanterna_core::common::time_format::format_clock as fmt_time;
/// `m:ss`, or `h:mm:ss` from one hour on (no leading zero on the largest unit).
pub use lanterna_core::common::time_format::format_clock_compact as fmt_bar_time;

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
        Rect::new(
            self.x - dx,
            self.y - dy,
            self.w + 2.0 * dx,
            self.h + 2.0 * dy,
        )
    }
}

/// The place of a known folder of the user (`FOLDERID_Pictures`...).
pub fn known_folder(
    id: &windows::core::GUID,
    flags: windows::Win32::UI::Shell::KNOWN_FOLDER_FLAG,
) -> windows::core::Result<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::SHGetKnownFolderPath;
    // SAFETY: the returned string is ours: it is copied, then freed with CoTaskMemFree.
    unsafe {
        let path = SHGetKnownFolderPath(id, flags, None)?;
        let folder = std::ffi::OsString::from_wide(path.as_wide());
        CoTaskMemFree(Some(path.0.cast()));
        Ok(folder.into())
    }
}

#[cfg(test)]
mod tests;
