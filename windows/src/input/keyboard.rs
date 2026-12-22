//! Keyboard input and keyboard focus.

use crate::app::App;
use crate::draw::Ui;
use crate::draw::widgets::WidgetId;
use crate::input::{self, Command, Mods};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_DOWN, VK_END, VK_HOME, VK_LEFT, VK_MENU, VK_NEXT,
    VK_PRIOR, VK_RIGHT, VK_SHIFT, VK_UP,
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
            | Command::FrameStep(_)
            | Command::LookStep { .. }
            | Command::ZoomView(_)
            | Command::ImageZoom(_)
            | Command::SubtitleDelay(_)
            | Command::AudioDelay(_)
    )
}

/// Computes the target `(volume, unmute)` when `Mute` or `Volume` holds keyboard focus.
fn volume_focus_key(
    id: WidgetId,
    vk: u16,
    mods: Mods,
    repeat: bool,
    current: f64,
    max: f64,
) -> Option<(f64, bool)> {
    if mods.ctrl || mods.alt || mods.shift {
        return None;
    }
    if !matches!(id, WidgetId::Mute | WidgetId::Volume) {
        return None;
    }
    let key = VIRTUAL_KEY(vk);
    if id == WidgetId::Volume {
        match key {
            VK_HOME => return (!repeat).then_some((0.0, false)),
            VK_END => {
                if repeat {
                    return None;
                }
                let target = if current < 100.0 { 100.0 } else { max };
                let clamped = target.min(max);
                return Some((clamped, clamped > 0.0));
            }
            VK_PRIOR => return Some((input::stepped_volume(current, 1, 10).min(max), true)),
            VK_NEXT => return Some((input::stepped_volume(current, -1, 10).min(max), false)),
            _ => {}
        }
    }
    match key {
        VK_LEFT | VK_DOWN => Some((input::stepped_volume(current, -1, 5).min(max), false)),
        VK_RIGHT | VK_UP => Some((input::stepped_volume(current, 1, 5).min(max), true)),
        _ => None,
    }
}

fn reconciled_focus_target(
    lost: WidgetId,
    empty_visible: bool,
    controls_visible: bool,
    has_media: bool,
    ui: &Ui,
) -> Option<WidgetId> {
    if empty_visible {
        ui.empty_widgets
            .iter()
            .find(|w| w.is_interactive())
            .map(|w| w.id)
    } else if lost.is_prompt() {
        ui.prompts
            .visible()
            .filter(|p| p.button.is_interactive())
            .map(|p| p.button.id)
            .next()
            .or_else(|| {
                (controls_visible && has_media)
                    .then(|| ui.bar.focus_order().into_iter().last())
                    .flatten()
            })
    } else if controls_visible && has_media {
        ui.bar.nearest_interactive(lost)
    } else {
        None
    }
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

    pub(crate) fn key_scope(&self) -> input::KeyScope {
        input::KeyScope::for_state(self.has_media, self.profile, self.is_360())
    }

    pub fn on_key_down(&mut self, vk: u16, repeat: bool) {
        let mods = Self::mods();
        if self.settings_open && self.settings_key(vk, mods, repeat) {
            self.activity();
            self.flush();
            return;
        }
        if self.next_prompt_key(vk, mods, repeat) {
            self.activity();
            self.flush();
            return;
        }
        // Any key stops a coasting or returning 360 view.
        self.cancel_view_motion();
        // While speaker or volume slider has keyboard focus, arrows (and Home/End/PageUp/PageDown on the slider) step the volume.
        if let Some(id) = self.focus {
            let max = if self.cast_active() {
                100.0
            } else {
                lanterna_core::VOLUME_MAX
            };
            let current = self.playback_view().volume;
            if let Some((v, unmute)) = volume_focus_key(id, vk, mods, repeat, current, max) {
                self.activity();
                self.set_volume(v, unmute);
                self.flush();
                return;
            }
        }
        let Some(cmd) = input::map_key(
            VIRTUAL_KEY(vk),
            mods,
            self.focus.is_some(),
            self.key_scope(),
        ) else {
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
        if self.settings_open {
            return;
        }
        if let Some(cmd) = input::map_char(c, self.key_scope()) {
            if repeat && !repeats(cmd) {
                return;
            }
            self.activity();
            self.execute(cmd);
            self.flush();
        }
    }

    pub(crate) fn focus_clear(&mut self) {
        self.focus_visible = false;
        if let Some(id) = self.focus.take()
            && let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(id))
        {
            w.focused = false;
            self.dirty_bar = true;
            self.dirty_empty = true;
        }
        self.sync_volume_expand();
    }

    pub(crate) fn set_focus(&mut self, target: Option<WidgetId>) {
        self.set_focus_with_visibility(target, true);
    }

    fn set_focus_with_visibility(&mut self, target: Option<WidgetId>, visible: bool) {
        if self.focus == target && self.focus_visible == visible {
            return;
        }
        self.focus_clear();
        if let Some(id) = target {
            self.focus = Some(id);
            self.focus_visible = visible;
            if let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(id)) {
                w.focused = visible;
            }
            self.dirty_bar = true;
            self.dirty_empty = true;
            self.sync_volume_expand();
            self.notify_focus_changed();
        }
    }

    pub(crate) fn is_widget_activatable(&self, id: WidgetId) -> bool {
        let Some(ui) = self.ui.as_ref() else {
            return false;
        };
        if id.is_prompt() {
            return ui
                .prompts
                .widget(id)
                .is_some_and(crate::draw::widgets::Widget::is_interactive);
        }
        if id.is_empty_state() {
            return self.empty_visible()
                && ui
                    .empty_widgets
                    .iter()
                    .any(|w| w.id == id && w.is_interactive());
        }
        self.controls_visible
            && self.has_media
            && ui
                .bar
                .widget(id)
                .is_some_and(crate::draw::widgets::Widget::is_interactive)
    }

    pub(crate) fn reconcile_focus(&mut self) {
        let Some(id) = self.focus else {
            return;
        };
        if self.is_widget_activatable(id) {
            return;
        }
        let next = self.ui.as_ref().and_then(|ui| {
            reconciled_focus_target(
                id,
                self.empty_visible(),
                self.controls_visible,
                self.has_media,
                ui,
            )
        });
        self.set_focus_with_visibility(next, self.focus_visible);
        if next.is_none() && !self.settings_open {
            crate::a11y::uia::raise_focus_changed(self.hwnd, crate::a11y::uia::ElemId::Root);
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
            let mut order = ui.bar.focus_order();
            order.extend(ui.prompts.visible().map(|p| p.button.id));
            order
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
        self.set_focus(Some(order[next]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::bottom_bar::BarView;
    use crate::platform::util::Rect;
    use crate::series::prompts::PromptButton;
    use lanterna_core::media::chapters::ChapterKind;
    use windows::Win32::Foundation::HWND;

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
            let cmd = input::map_char(c, input::KeyScope::Timed).expect("speed key is bound");
            assert!(!repeats(cmd));
        }
    }

    #[test]
    fn volume_slider_keys_support_home_end_and_page_steps() {
        let plain = Mods::default();
        let max = lanterna_core::VOLUME_MAX;
        assert_eq!(
            volume_focus_key(WidgetId::Volume, VK_HOME.0, plain, false, 75.0, max),
            Some((0.0, false))
        );
        assert_eq!(
            volume_focus_key(WidgetId::Volume, VK_END.0, plain, false, 75.0, max),
            Some((100.0, true))
        );
        assert_eq!(
            volume_focus_key(WidgetId::Volume, VK_END.0, plain, false, 100.0, max),
            Some((130.0, true))
        );
        assert_eq!(
            volume_focus_key(WidgetId::Volume, VK_END.0, plain, true, 100.0, max),
            None
        );
        assert_eq!(
            volume_focus_key(WidgetId::Volume, VK_END.0, plain, false, 100.0, 100.0),
            Some((100.0, true))
        );
        assert_eq!(
            volume_focus_key(WidgetId::Volume, VK_PRIOR.0, plain, false, 95.0, max),
            Some((105.0, true))
        );
        assert_eq!(
            volume_focus_key(WidgetId::Volume, VK_NEXT.0, plain, false, 105.0, max),
            Some((95.0, false))
        );
        assert_eq!(
            volume_focus_key(WidgetId::Mute, VK_HOME.0, plain, false, 75.0, max),
            None
        );
    }

    #[test]
    fn disappearing_prompt_moves_focus_to_survivor_or_clears_when_hidden() {
        let mut ui = Ui::new(HWND::default(), 1.0, (800, 450)).unwrap();
        ui.apply_bar_view(
            &BarView {
                has_media: true,
                duration: 120.0,
                ..BarView::default()
            },
            false,
        );
        ui.set_skip(Some(PromptButton::skip(
            ChapterKind::Intro,
            "Skip intro",
            None,
        )));
        ui.prompts.layout(Rect::new(0.0, 350.0, 800.0, 60.0), true);
        assert_eq!(
            reconciled_focus_target(WidgetId::NextPlay, false, true, true, &ui),
            Some(WidgetId::Skip)
        );
        ui.clear_prompts();
        assert_eq!(
            reconciled_focus_target(WidgetId::NextPlay, false, true, true, &ui),
            Some(WidgetId::Fullscreen)
        );
        assert_eq!(
            reconciled_focus_target(WidgetId::NextPlay, false, false, true, &ui),
            None
        );
    }
}
