//! The pointer, the wheel, the keys and the timers of the transcript panel. The model decides what
//! they do; here they are brought to it in its own coordinates.

use std::time::{Duration, Instant};

use lanterna_core::panels::transcript::{PanelKey, Part};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetCapture, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_SPACE,
    VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use crate::a11y::uia::{self, ElemId};
use crate::app::{App, TIMER_TRANSCRIPT, TIMER_TRANSCRIPT_TIP};
use crate::draw::TooltipView;
use crate::input::Mods;
use crate::theme;
use crate::transcript::TranscriptView;

/// What a tooltip of the panel names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tip {
    Button(Part),
    /// The message, whole: it may be elided.
    Message,
}

/// How far a notch of the wheel moves the list.
const WHEEL_DIP: f32 = 54.0;

impl App {
    fn transcript_view(&mut self) -> Option<&mut TranscriptView> {
        self.ui.as_mut().and_then(|u| u.transcript.as_mut())
    }

    fn transcript_model(
        &mut self,
    ) -> Option<&mut lanterna_core::panels::transcript::TranscriptPanel> {
        self.ui
            .as_mut()
            .and_then(|u| u.transcript.as_mut())
            .map(|view| &mut view.model)
    }

    /// The panel has the keys: it is on screen and shows its focus ring.
    pub(crate) fn transcript_has_keys(&self) -> bool {
        self.ui.as_ref().is_some_and(|u| {
            u.transcript_area().is_some()
                && u.transcript.as_ref().is_some_and(|v| v.model.focus_visible)
        }) && !self.overlay_hides_bar()
    }

    /// The keyboard is elsewhere: the ring goes.
    pub(crate) fn transcript_blur(&mut self) {
        if let Some(view) = self.ui.as_mut().and_then(|u| u.transcript.as_mut())
            && view.model.focus_visible
        {
            view.model.focus_visible = false;
            view.dirty.set(true);
        }
    }

    // ------------------------------------------------------------------ pointer

    /// The pointer moved, or left the window (`None`).
    pub(crate) fn transcript_hover(&mut self, at: Option<(i32, i32)>) {
        let Some(ui) = &mut self.ui else { return };
        let point = at.and_then(|(x, y)| ui.transcript_point(x, y));
        let Some(view) = &mut ui.transcript else {
            return;
        };
        let hot = point.and_then(|(x, y)| view.model.hit(x, y));
        let on_message = point.is_some_and(|(x, y)| {
            view.message()
                .is_some_and(|(_, r)| r.contains(x, y) && hot.is_none())
        });
        if view.model.hot != hot {
            view.model.hot = hot;
            view.dirty.set(true);
        }
        let tip = match hot {
            Some(Part::Line(_)) => None,
            Some(part) => Some(Tip::Button(part)),
            None => on_message.then_some(Tip::Message),
        };
        if self.transcript.tip.map(|(tip, _)| tip) == tip {
            return;
        }
        self.transcript.tip = tip.map(|tip| (tip, false));
        // SAFETY: plain timer calls on our own window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_TRANSCRIPT_TIP);
            if tip.is_some() {
                SetTimer(
                    Some(self.hwnd),
                    TIMER_TRANSCRIPT_TIP,
                    theme::BAR_TOOLTIP_DELAY.as_millis() as u32,
                    None,
                );
            }
        }
    }

    pub fn on_transcript_tip_timer(&mut self) {
        // SAFETY: plain timer call on our own window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_TRANSCRIPT_TIP);
        }
        if let Some((_, due)) = &mut self.transcript.tip {
            *due = true;
        }
        self.update_tooltip();
        self.flush();
    }

    /// The tooltip of the panel that is due now.
    pub(crate) fn transcript_tooltip_view(&self) -> Option<TooltipView> {
        let (tip, true) = self.transcript.tip? else {
            return None;
        };
        if !self.mouse_inside || self.menu_open || self.overlay_hides_bar() {
            return None;
        }
        let ui = self.ui.as_ref()?;
        let view = ui.transcript.as_ref()?;
        let (text, rect) = match tip {
            Tip::Button(part) => (view.tooltip(part)?, ui.transcript_part_px(part)?),
            Tip::Message => {
                let (text, r) = view.message_tooltip()?;
                let r = lanterna_core::controls::Rect::new(r.x, r.y, r.w, r.h);
                (text, ui.transcript_rect_to_px(r)?)
            }
        };
        Some(TooltipView {
            text,
            chapter: None,
            anchor_px: rect.center().0,
            above_px: Some(rect.y),
            prompt: None,
            with_thumb: false,
        })
    }

    /// A press on the panel stays in it. False when it is elsewhere.
    pub(crate) fn transcript_press(&mut self, x: i32, y: i32) -> bool {
        let Some(ui) = &mut self.ui else { return false };
        let Some((px, py)) = ui.transcript_point(x, y) else {
            return false;
        };
        let Some(view) = &mut ui.transcript else {
            return false;
        };
        view.model.pressed = view.model.hit(px, py);
        view.dirty.set(true);
        if view.model.pressed.is_some() {
            // SAFETY: capturing the mouse for our own window.
            unsafe {
                SetCapture(self.hwnd);
            }
        }
        self.transcript.tip = None;
        true
    }

    /// The end of a press that began on the panel.
    pub(crate) fn transcript_release(&mut self, x: i32, y: i32) -> bool {
        let Some(ui) = &mut self.ui else { return false };
        let point = ui.transcript_point(x, y);
        let Some(view) = &mut ui.transcript else {
            return false;
        };
        let Some(part) = view.model.pressed.take() else {
            return false;
        };
        view.dirty.set(true);
        if point.and_then(|(x, y)| view.model.hit(x, y)) == Some(part) {
            let outcome = view.model.click(part);
            self.transcript_outcome(outcome);
            self.transcript_changed();
        }
        true
    }

    pub(crate) fn transcript_capture_lost(&mut self) {
        if let Some(view) = self.ui.as_mut().and_then(|u| u.transcript.as_mut())
            && view.model.pressed.take().is_some()
        {
            view.dirty.set(true);
        }
    }

    /// The wheel over the panel scrolls it. False when it turned elsewhere.
    pub(crate) fn transcript_wheel(&mut self, delta: i32, at: (i32, i32)) -> bool {
        let over = self
            .ui
            .as_ref()
            .is_some_and(|u| u.transcript_point(at.0, at.1).is_some());
        if !over {
            return false;
        }
        if let Some(view) = self.transcript_view() {
            let by = -(delta as f32) / 120.0 * WHEEL_DIP;
            view.measured(|model, measure| model.scroll_by(by, Instant::now(), measure));
        }
        // What is under the pointer is another line now.
        self.transcript_hover(Some(at));
        self.transcript_changed();
        true
    }

    // ------------------------------------------------------------------ keys

    /// A key while the panel has them. False: it is for the player.
    pub(crate) fn transcript_key(&mut self, vk: u16, mods: Mods, repeat: bool) -> bool {
        if !self.transcript_has_keys() || mods.primary || mods.alt {
            return false;
        }
        let key = match windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk) {
            VK_UP => PanelKey::Line(-1),
            VK_DOWN => PanelKey::Line(1),
            VK_PRIOR => PanelKey::Page(-1),
            VK_NEXT => PanelKey::Page(1),
            VK_HOME => PanelKey::Home,
            VK_END => PanelKey::End,
            VK_ESCAPE => PanelKey::Escape,
            VK_RETURN | VK_SPACE if repeat => return true,
            VK_RETURN | VK_SPACE => PanelKey::Activate,
            VK_TAB => PanelKey::Tab {
                backwards: mods.shift,
            },
            _ => return false,
        };
        let Some(model) = self.transcript_model() else {
            return false;
        };
        if let PanelKey::Tab { backwards } = key
            && model.tab_leaves(backwards)
            && self.focus_bar_end(backwards)
        {
            return true;
        }
        let Some(view) = self.transcript_view() else {
            return false;
        };
        let outcome = view.measured(|model, measure| model.key(key, measure));
        let moved = !matches!(key, PanelKey::Activate | PanelKey::Escape);
        self.transcript_outcome(outcome);
        self.transcript_changed();
        if moved {
            self.transcript_focus_changed();
        }
        true
    }

    /// Tab comes into the panel from the player. False when it has no stop to give.
    pub(crate) fn transcript_enter(&mut self, backwards: bool) -> bool {
        if !self
            .ui
            .as_ref()
            .is_some_and(|u| u.transcript_area().is_some())
        {
            return false;
        }
        self.focus_clear();
        let Some(view) = self.transcript_view() else {
            return false;
        };
        view.measured(|model, measure| model.key(PanelKey::Tab { backwards }, measure));
        let entered = view.model.focus_visible;
        if entered {
            self.transcript_changed();
            self.transcript_focus_changed();
        }
        entered
    }

    /// Puts the keyboard on a part, for a screen reader.
    pub(crate) fn transcript_focus(&mut self, part: Part) {
        // A screen reader may still hold a line or button that an overlay now covers.
        if self.overlay_hides_bar() {
            return;
        }
        self.focus_clear();
        if self
            .transcript_view()
            .is_some_and(|view| view.measured(|model, measure| model.focus_part(part, measure)))
        {
            self.transcript_changed();
            self.transcript_focus_changed();
        }
    }

    fn transcript_focus_changed(&mut self) {
        if let Some(model) = self.transcript_model() {
            let id = ElemId::of_part(model.focus);
            uia::raise_focus_changed(self.hwnd, id);
        }
    }

    // ------------------------------------------------------------------ time

    /// Runs only while the model waits for the time: a paused list or a notice.
    pub(crate) fn transcript_timer(&mut self) {
        let now = Instant::now();
        let wait = self.transcript_model().and_then(|model| {
            model.needs_tick().then(|| {
                model.next_tick().map_or(Duration::from_secs(1), |at| {
                    at.saturating_duration_since(now)
                })
            })
        });
        // SAFETY: plain timer calls on our own window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_TRANSCRIPT);
            if let Some(wait) = wait {
                let millis = wait.as_millis().clamp(20, 60_000) as u32;
                SetTimer(Some(self.hwnd), TIMER_TRANSCRIPT, millis, None);
            }
        }
    }

    pub fn on_transcript_timer(&mut self) {
        if self
            .transcript_view()
            .is_some_and(|view| view.measured(|model, measure| model.tick(Instant::now(), measure)))
        {
            self.transcript_changed();
        } else {
            self.transcript_timer();
        }
    }
}
