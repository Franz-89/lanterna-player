//! The About panel on the application side: it shares the overlay slot (and the layout of the
//! control bar) with the settings, so opening one closes the other. It lists the libraries read
//! from `licenses\README.txt` next to the executable and opens the licence files in Explorer.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_OEM_COMMA};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

use crate::app::App;
use crate::draw::Ui;
use crate::input::Mods;
use crate::panels::about::about_panel::{self, AboutPanel, Component, Outcome, Part};
use crate::panels::overlay::OverlayKind;
use crate::panels::overlay_input::{OverlayModel, nav_key, scroll_key};
use crate::platform::util::wide;

/// Name of the third-party notices file installed next to the executable.
pub const NOTICES_FILE: &str = "THIRD-PARTY-NOTICES.txt";

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(Path::to_path_buf)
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
    let result = unsafe {
        ShellExecuteW(
            Some(hwnd),
            w!("open"),
            PCWSTR(target.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if (result.0 as isize) <= 32 {
        log::warn!(
            "cannot open {}: ShellExecute returned {}",
            path.display(),
            result.0 as isize
        );
    }
}

impl OverlayModel for AboutPanel {
    type Part = Part;
    fn hot_mut(&mut self) -> &mut Option<Part> {
        &mut self.hot
    }
    fn pressed_mut(&mut self) -> &mut Option<Part> {
        &mut self.pressed
    }
    fn wheel_scroll(&mut self, delta: f32) {
        self.scroll_by(delta);
    }
}

impl App {
    pub(crate) fn open_about(&mut self) {
        if (self.settings_open && self.about_open) || self.win.is_pip() || self.ui.is_none() {
            return;
        }
        if self.leave_editor_for(App::open_about) {
            return;
        }
        let dir = exe_dir().unwrap_or_default();
        let components = read_components(&dir);
        let has_licences = dir.join("licenses").is_dir();
        let has_notices = dir.join(NOTICES_FILE).is_file();
        self.show_overlay(OverlayKind::About, |app| {
            app.with_ui(|ui| ui.open_about(components, has_licences, has_notices));
        });
    }

    pub(super) fn about_model(&mut self) -> Option<&mut AboutPanel> {
        self.ui.as_mut().and_then(|u| u.about_mut())
    }

    pub(crate) fn about_ref(&self) -> Option<&AboutPanel> {
        self.ui
            .as_ref()
            .and_then(|u| u.settings.as_ref())
            .and_then(|s| s.about.as_ref())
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
                if let Some(file) = exe_dir()
                    .map(|d| d.join(NOTICES_FILE))
                    .filter(|f| f.is_file())
                {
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
        let Some(outcome) = self.about_model().map(|m| m.click(part)) else {
            return false;
        };
        self.about_outcome(outcome);
        true
    }

    pub(crate) fn about_hover(&mut self, x: i32, y: i32) {
        self.overlay_hover(x, y, Ui::about_hit, Self::about_model);
    }

    pub(crate) fn about_button_down(&mut self, x: i32, y: i32) -> bool {
        self.overlay_press(x, y, Ui::about_hit, Self::about_model)
    }

    pub(crate) fn about_button_up(&mut self, x: i32, y: i32) -> bool {
        let Some((part, still_over)) = self.overlay_release(x, y, Ui::about_hit, Self::about_model)
        else {
            return false;
        };
        self.dirty_settings = true;
        if still_over {
            self.about_click(part);
        }
        true
    }

    pub(crate) fn about_capture_lost(&mut self) {
        self.overlay_capture_lost(Self::about_model);
    }

    pub(crate) fn about_wheel(&mut self, delta: i32) -> bool {
        self.overlay_wheel(delta, Ui::about_hit, Self::about_model)
    }

    pub(crate) fn about_key(&mut self, vk: u16, mods: Mods) -> bool {
        let key = match vk {
            v if v == VK_ESCAPE.0 => {
                self.close_settings();
                return true;
            }
            v if v == VK_OEM_COMMA.0 && mods.primary => {
                // The settings take the overlay over.
                self.open_settings();
                return true;
            }
            _ => {
                if let Some(scroll) = scroll_key(vk) {
                    if let Some(m) = self.about_model() {
                        m.scroll_key(scroll);
                    }
                    self.dirty_settings = true;
                    return true;
                }
                match nav_key(vk, mods) {
                    Some(key) => key,
                    None => return false,
                }
            }
        };
        if mods.primary || mods.alt {
            return false;
        }
        if let Some(outcome) = self.about_model().map(|m| m.key(key)) {
            self.about_outcome(outcome);
        }
        self.notify_focus_changed();
        true
    }
}
