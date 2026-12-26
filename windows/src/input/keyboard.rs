//! Keyboard input and keyboard focus.

use crate::app::App;
use crate::draw::Ui;
use crate::draw::widgets::WidgetId;
use crate::input::{self, Mods};
use lanterna_core::input::{VolumeControl, volume_key};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT,
};

/// The volume control `id` is, for the keys that move it while it has the keyboard focus.
fn volume_control(id: WidgetId) -> Option<VolumeControl> {
    match id {
        WidgetId::Mute => Some(VolumeControl::Mute),
        WidgetId::Volume => Some(VolumeControl::Slider),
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
                primary: down(VK_CONTROL),
                control: false,
                shift: down(VK_SHIFT),
                alt: down(VK_MENU),
            }
        }
    }

    pub(crate) fn key_scope(&self) -> input::KeyScope {
        input::KeyScope::for_state(self.has_media, self.profile)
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
        if self.transcript_key(vk, mods, repeat) {
            self.activity();
            self.flush();
            return;
        }
        // Any key stops a coasting or returning 360 view.
        self.cancel_view_motion();
        // While speaker or volume slider has keyboard focus, arrows (and Home/End/PageUp/PageDown on the slider) step the volume.
        if let Some(control) = self.focus.and_then(volume_control)
            && let Some(key) = input::key_of(VIRTUAL_KEY(vk), mods)
        {
            let max = lanterna_core::volume_limit(self.cast_active());
            let current = self.playback_view().volume;
            let step = self.settings.volume_step;
            if let Some((v, unmute)) = volume_key(control, key, mods, repeat, current, step, max) {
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
        if repeat && !cmd.repeats() {
            return;
        }
        self.execute(cmd);
        self.flush();
    }

    /// `repeat` is the auto-repeat bit of the message: a held `[` or `]` changes the speed once, like the
    /// macOS and Linux apps.
    pub fn on_char(&mut self, c: char, repeat: bool) {
        if self.overlay_hides_bar() {
            return;
        }
        if let Some(cmd) = input::map_char(c, self.key_scope()) {
            if repeat && !cmd.repeats() {
                return;
            }
            self.activity();
            self.execute(cmd);
            self.flush();
        }
    }

    pub(crate) fn focus_clear(&mut self) {
        self.focus_visible = false;
        self.transcript_blur();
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
        // The transcript panel is between the last stop of the player and the first.
        let past_end = match (current, backwards) {
            (Some(i), false) => i + 1 == order.len(),
            (Some(i), true) => i == 0,
            (None, _) => backwards,
        };
        if past_end && self.transcript_enter(backwards) {
            return;
        }
        let next = match (current, backwards) {
            (None, false) => 0,
            (None, true) => order.len() - 1,
            (Some(i), false) => (i + 1) % order.len(),
            (Some(i), true) => (i + order.len() - 1) % order.len(),
        };
        self.set_focus(Some(order[next]));
    }

    /// Tab left the transcript panel: the player's first stop, or its last going `backwards`. False
    /// when the player has none.
    pub(crate) fn focus_bar_end(&mut self, backwards: bool) -> bool {
        let Some(ui) = &self.ui else { return false };
        let mut order = ui.bar.focus_order();
        order.extend(ui.prompts.visible().map(|p| p.button.id));
        let end = if backwards {
            order.last()
        } else {
            order.first()
        };
        let Some(end) = end
            .copied()
            .filter(|_| self.controls_visible && self.has_media)
        else {
            return false;
        };
        self.set_focus(Some(end));
        true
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
    fn disappearing_prompt_moves_focus_to_survivor_or_clears_when_hidden() {
        let mut ui = Ui::new(HWND::default(), 1.0, (800, 450)).unwrap();
        ui.apply_bar_view(
            &BarView {
                facts: lanterna_core::controls::BarFacts {
                    has_media: true,
                    ..Default::default()
                },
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
        ui.prompts = crate::series::prompts::Prompts::default();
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
