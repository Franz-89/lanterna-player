//! Saving a screenshot of the video.

use crate::app::App;
use crate::controls::osd::Osd;
use crate::strings::{self, Key};
use lanterna_core::media::formats::{ScreenshotNamePolicy, screenshot_name};
use std::path::PathBuf;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::{FOLDERID_Pictures, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

impl App {
    pub(crate) fn screenshot(&mut self) {
        if self.win.audio {
            return;
        }
        let Some(dir) = screenshots_dir() else {
            self.osd(Osd::error(Key::ScreenshotFailed));
            return;
        };
        let name = screenshot_name(
            &self.title,
            strings::app_name(),
            &local_timestamp(),
            ScreenshotNamePolicy::WINDOWS_LINUX,
        );
        let path = dir.join(name);
        self.engine.run_notify(
            "screenshot",
            Key::ScreenshotSaved,
            Key::ScreenshotFailed,
            move |p| {
                std::fs::create_dir_all(&dir)?;
                p.screenshot(&path)
            },
        );
    }
}

fn local_timestamp() -> String {
    // SAFETY: no arguments; returns a plain struct.
    let t = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}-{:02}-{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

/// `Pictures\Lanterna`, where screenshots go.
pub fn screenshots_dir() -> Option<PathBuf> {
    // SAFETY: the returned string is copied and freed with CoTaskMemFree.
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(|s| PathBuf::from(s).join(strings::app_name()))
    }
}
