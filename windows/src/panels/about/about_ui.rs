//! The About panel on the application side: it shares the overlay slot (and the layout of the
//! control bar) with the settings, so opening one closes the other. It lists the libraries read
//! from `licenses\README.txt` next to the executable and opens the licence files in Explorer.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_NEXT, VK_OEM_COMMA, VK_PRIOR, VK_RETURN, VK_RIGHT,
    VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

use crate::app::App;
use crate::panels::settings::settings_ui::WHEEL_STEP;
use crate::input::Mods;
use crate::theme;
use crate::panels::about::about_panel::{self, AboutPanel, Component, Outcome, Part, Scroll};
use crate::draw::anim::Target;
use crate::panels::settings::settings_panel::PanelKey;
use crate::platform::util::wide;

/// Name of the third-party notices file installed next to the executable.
pub const NOTICES_FILE: &str = "THIRD-PARTY-NOTICES.txt";

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

/// Components listed in `<dir>\licenses\README.txt`; empty when the file is missing.
fn read_components(dir: &Path) -> Vec<Component> {
    std::fs::read(dir.join("licenses").join("README.txt"))
        .map(|b| about_panel::parse_components(&String::from_utf8_lossy(&b)))
        .unwrap_or_default()
}

/// Opens a file or folder with its default handler (Explorer for a folder).
fn shell_open(hwnd: HWND, path: &Path) {
    let target = wide(&path.to_string_lossy());
    // SAFETY: `target` is NUL terminated and outlives the call; values above 32 mean success.
    let result = unsafe { ShellExecuteW(Some(hwnd), w!("open"), PCWSTR(target.as_ptr()), None, None, SW_SHOWNORMAL) };
    if (result.0 as isize) <= 32 {
        log::warn!("cannot open {}: ShellExecute returned {}", path.display(), result.0 as isize);
    }
}

impl App {
    pub(crate) fn open_about(&mut self) {
        if (self.settings_open && self.about_open) || self.win.is_pip() || self.ui.is_none() {
            return;
        }
        let dir = exe_dir().unwrap_or_default();
        let components = read_components(&dir);
        let has_licences = dir.join("licenses").is_dir();
        let has_notices = dir.join(NOTICES_FILE).is_file();
        self.settings_open = true;
        self.about_open = true;
        self.shortcuts_open = false;
        self.release_playlist_capture();
        self.playlist_open = false;
        self.focus_clear();
        self.with_ui(|ui| ui.open_about(components, has_licences, has_notices));
        self.set_hover(None);
        self.update_tooltip();
        self.animate(Target::Settings, 1.0, theme::SETTINGS_FADE);
        self.dirty_settings = true;
        self.show_controls();
        self.flush();
    }

    fn about_model(&mut self) -> Option<&mut AboutPanel> {
        self.ui.as_mut().and_then(|u| u.about_mut())
    }

    pub(crate) fn about_ref(&self) -> Option<&AboutPanel> {
        self.ui.as_ref().and_then(|u| u.settings.as_ref()).and_then(|s| s.about.as_ref())
    }

    /// Performs what the panel asked for.
    pub(super) fn about_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::None => {}
            Outcome::Close => self.close_settings(),
            Outcome::OpenLicences => {
                if let Some(dir) = exe_dir() {
                    shell_open(self.hwnd, &dir.join("licenses"));
                }
            }
            Outcome::OpenNotices => {
                if let Some(file) = exe_dir().map(|d| d.join(NOTICES_FILE)).filter(|f| f.is_file()) {
                    shell_open(self.hwnd, &file);
                }
            }
        }
        self.dirty_settings = true;
    }

    pub(crate) fn about_click(&mut self, part: Part) -> bool {
        if !self.about_open {
            return false;
        }
        let Some(outcome) = self.about_model().map(|m| m.click(part)) else { return false };
        self.about_outcome(outcome);
        true
    }

    pub(crate) fn about_hover(&mut self, x: i32, y: i32) {
        let hit = self.ui.as_ref().and_then(|u| u.about_hit(x, y)).flatten();
        let pressed = self.about_model().is_some_and(|m| m.pressed.is_some());
        if let Some(m) = self.about_model()
            && m.hot != hit
            && !pressed
        {
            m.hot = hit;
            self.dirty_settings = true;
        }
    }

    pub(crate) fn about_button_down(&mut self, x: i32, y: i32) -> bool {
        match self.ui.as_ref().and_then(|u| u.about_hit(x, y)) {
            None => {
                // A click outside dismisses the panel and does nothing else.
                self.ignore_next_up = true;
                self.close_settings();
            }
            Some(None) => self.ignore_next_up = true,
            Some(Some(part)) => {
                if let Some(m) = self.about_model() {
                    m.pressed = Some(part);
                }
                self.dirty_settings = true;
                // SAFETY: capturing the mouse for our own window.
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
        }
        true
    }

    pub(crate) fn about_button_up(&mut self, x: i32, y: i32) -> bool {
        let Some(part) = self.about_model().and_then(|m| m.pressed.take()) else { return false };
        // SAFETY: releasing our own capture.
        unsafe {
            let _ = ReleaseCapture();
        }
        let still_over = self.ui.as_ref().and_then(|u| u.about_hit(x, y)).flatten() == Some(part);
        self.dirty_settings = true;
        if still_over {
            self.about_click(part);
        }
        true
    }

    pub(crate) fn about_capture_lost(&mut self) {
        if let Some(m) = self.about_model() {
            m.pressed = None;
            self.dirty_settings = true;
        }
    }

    pub(crate) fn about_wheel(&mut self, delta: i32) -> bool {
        let over = self.ui.as_ref().is_some_and(|u| u.about_hit(self.mouse.0, self.mouse.1).is_some());
        if over && let Some(m) = self.about_model() {
            m.scroll_by(-(delta.signum() as f32) * WHEEL_STEP);
            self.dirty_settings = true;
        }
        over
    }

    pub(crate) fn about_key(&mut self, vk: u16, mods: Mods) -> bool {
        let key = match vk {
            v if v == VK_TAB.0 => PanelKey::Tab { backwards: mods.shift },
            v if v == VK_LEFT.0 => PanelKey::Left,
            v if v == VK_RIGHT.0 => PanelKey::Right,
            v if v == VK_UP.0 => PanelKey::Up,
            v if v == VK_DOWN.0 => PanelKey::Down,
            v if v == VK_SPACE.0 || v == VK_RETURN.0 => PanelKey::Activate,
            v if v == VK_ESCAPE.0 => {
                self.close_settings();
                return true;
            }
            v if v == VK_OEM_COMMA.0 && mods.ctrl => {
                // The settings take the overlay over.
                self.open_settings();
                return true;
            }
            v if v == VK_PRIOR.0 || v == VK_NEXT.0 || v == VK_HOME.0 || v == VK_END.0 => {
                let scroll = match v {
                    x if x == VK_PRIOR.0 => Scroll::Page(-1),
                    x if x == VK_NEXT.0 => Scroll::Page(1),
                    x if x == VK_HOME.0 => Scroll::Home,
                    _ => Scroll::End,
                };
                if let Some(m) = self.about_model() {
                    m.scroll_key(scroll);
                }
                self.dirty_settings = true;
                return true;
            }
            _ => return false,
        };
        if mods.ctrl || mods.alt {
            return false;
        }
        if let Some(outcome) = self.about_model().map(|m| m.key(key)) {
            self.about_outcome(outcome);
        }
        self.notify_focus_changed();
        true
    }
}
