//! Keyboard input and keyboard focus.

use crate::app::App;
use crate::input::{self, Command, Mods};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT,
};

/// Whether holding the key keeps repeating the command: seeking, volume, stepping, 360 view and delays do,
/// every other command runs once per press.
fn repeats(cmd: Command) -> bool {
    matches!(
        cmd,
        Command::SeekStep(_)
            | Command::SeekSecs(_)
            | Command::VolumeStep(_)
            | Command::FrameOrMinute(_)
            | Command::LookStep { .. }
            | Command::ZoomView(_)
            | Command::SubtitleDelay(_)
            | Command::AudioDelay(_)
    )
}

impl App {
    pub(crate) fn mods() -> Mods {
        // SAFETY: plain key state queries.
        unsafe {
            let down = |vk: VIRTUAL_KEY| GetKeyState(i32::from(vk.0)) < 0;
            Mods {
                ctrl: down(VK_CONTROL),
                shift: down(VK_SHIFT),
                alt: down(VK_MENU),
            }
        }
    }

    pub fn on_key_down(&mut self, vk: u16, repeat: bool) {
        if self.settings_open && self.settings_key(vk, Self::mods(), repeat) {
            self.activity();
            self.flush();
            return;
        }
        if self.next_card_key(vk) {
            self.activity();
            self.flush();
            return;
        }
        // Any key stops a coasting or returning 360 view.
        self.cancel_view_motion();
        let Some(cmd) = input::map_key(VIRTUAL_KEY(vk), Self::mods(), self.focus.is_some()) else {
            return;
        };
        self.activity();
        if repeat && !repeats(cmd) {
            return;
        }
        self.execute(cmd);
        self.flush();
    }

    /// `repeat` is the auto-repeat bit of the message: a held `[` or `]` changes the speed once, like the
    /// macOS and Linux apps.
    pub fn on_char(&mut self, c: char, repeat: bool) {
        if let Some(cmd) = input::map_char(c) {
            if repeat && !repeats(cmd) {
                return;
            }
            self.activity();
            self.execute(cmd);
            self.flush();
        }
    }

    pub(crate) fn focus_clear(&mut self) {
        if let Some(id) = self.focus.take()
            && let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(id))
        {
            w.focused = false;
            self.dirty_bar = true;
            self.dirty_empty = true;
        }
    }

    pub(crate) fn move_focus(&mut self, backwards: bool) {
        let Some(ui) = &self.ui else { return };
        let order = if self.empty_visible() {
            ui.empty_widgets
                .iter()
                .filter(|w| w.is_interactive())
                .map(|w| w.id)
                .collect()
        } else if self.controls_visible && self.has_media {
            ui.bar.focus_order()
        } else {
            return;
        };
        if order.is_empty() {
            return;
        }
        let current = self
            .focus
            .and_then(|f| order.iter().position(|id| *id == f));
        let next = match (current, backwards) {
            (None, false) => 0,
            (None, true) => order.len() - 1,
            (Some(i), false) => (i + 1) % order.len(),
            (Some(i), true) => (i + order.len() - 1) % order.len(),
        };
        self.focus_clear();
        self.focus = Some(order[next]);
        if let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(order[next])) {
            w.focused = true;
        }
        self.dirty_bar = true;
        self.dirty_empty = true;
        self.notify_focus_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_continuous_commands_repeat() {
        assert!(repeats(Command::SeekStep(1)));
        assert!(repeats(Command::VolumeStep(-1)));
        assert!(!repeats(Command::SpeedStep(1)));
        assert!(!repeats(Command::TogglePause));
    }

    #[test]
    fn the_speed_keys_do_not_repeat() {
        for c in ['[', ']'] {
            let cmd = input::map_char(c).expect("speed key is bound");
            assert!(!repeats(cmd));
        }
    }
}
