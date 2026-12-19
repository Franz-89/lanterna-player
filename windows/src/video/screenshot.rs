//! Saving a screenshot of the video.

use crate::controls::osd::Osd;
use crate::app::App;
use windows::Win32::System::SystemInformation::GetLocalTime;
use crate::dialogs::self;
use crate::strings::{self, Key};

impl App {
    pub(crate) fn screenshot(&mut self) {
        if self.win.audio {
            return;
        }
        let Some(dir) = dialogs::screenshots_dir() else {
            self.osd(Osd::error(Key::ScreenshotFailed));
            return;
        };
        let base = sanitize_file_name(&self.title);
        let base = if base.is_empty() { strings::app_name().to_string() } else { base };
        let path = dir.join(format!("{base} {}.png", local_timestamp()));
        self.engine.run_notify("screenshot", Key::ScreenshotSaved, Key::ScreenshotFailed, move |p| {
            std::fs::create_dir_all(&dir)?;
            p.screenshot(&path)
        });
    }
}

fn local_timestamp() -> String {
    // SAFETY: no arguments; returns a plain struct.
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

fn sanitize_file_name(s: &str) -> String {
    let cleaned: String = s.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c }).collect();
    let trimmed = cleaned.trim().trim_end_matches('.').to_string();
    trimmed.chars().take(60).collect::<String>().trim().to_string()
}

#[cfg(test)]
mod tests;
