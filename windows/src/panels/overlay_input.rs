//! Pointer and key handling shared by the four overlay panels (settings, about, shortcuts, playlist): hover,
//! press with mouse capture, release, capture loss, wheel, and the decoding of the navigation keys. Each panel
//! keeps what is its own: what a click does, which keys it consumes and its focus policy.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, VK_DOWN, VK_END, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN,
    VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
};

use crate::app::App;
use crate::draw::Ui;
use crate::input::Mods;
use crate::panels::scroll::Scroll;
use crate::panels::settings::settings_panel::PanelKey;
use crate::panels::settings::settings_ui::WHEEL_STEP;
use crate::platform::util::WHEEL_NOTCH;

/// What the pointer handling needs from a panel model.
pub(crate) trait OverlayModel {
    type Part: Copy + PartialEq;
    fn hot_mut(&mut self) -> &mut Option<Self::Part>;
    fn pressed_mut(&mut self) -> &mut Option<Self::Part>;
    fn wheel_scroll(&mut self, delta: f32);
}

/// How the pointer hit test of a panel is asked of the compositor.
pub(crate) type HitFn<P> = fn(&Ui, i32, i32) -> Option<Option<P>>;
/// How the application reaches the model of a panel.
pub(crate) type ModelFn<M> = for<'a> fn(&'a mut App) -> Option<&'a mut M>;

/// Moves the hover to `hit` unless a press is held; true when it changed.
pub(crate) fn update_hover<M: OverlayModel>(model: &mut M, hit: Option<M::Part>) -> bool {
    if *model.hot_mut() != hit && model.pressed_mut().is_none() {
        *model.hot_mut() = hit;
        true
    } else {
        false
    }
}

/// Dip scrolled for one wheel report: a notch up scrolls towards the start, a smaller report (precision
/// touchpad, free-spinning wheel) scrolls its share of a notch.
pub(crate) fn wheel_offset(delta: i32) -> f32 {
    -(delta as f32) / WHEEL_NOTCH as f32 * WHEEL_STEP
}

/// The navigation keys the settings, About and shortcuts panels translate the same way.
pub(crate) fn nav_key(vk: u16, mods: Mods) -> Option<PanelKey> {
    match vk {
        v if v == VK_TAB.0 => Some(PanelKey::Tab {
            backwards: mods.shift,
        }),
        v if v == VK_LEFT.0 => Some(PanelKey::Left),
        v if v == VK_RIGHT.0 => Some(PanelKey::Right),
        v if v == VK_UP.0 => Some(PanelKey::Up),
        v if v == VK_DOWN.0 => Some(PanelKey::Down),
        v if v == VK_SPACE.0 || v == VK_RETURN.0 => Some(PanelKey::Activate),
        _ => None,
    }
}

/// Page Up, Page Down, Home and End as scroll keys.
pub(crate) fn scroll_key(vk: u16) -> Option<Scroll> {
    match vk {
        v if v == VK_PRIOR.0 => Some(Scroll::Page(-1)),
        v if v == VK_NEXT.0 => Some(Scroll::Page(1)),
        v if v == VK_HOME.0 => Some(Scroll::Home),
        v if v == VK_END.0 => Some(Scroll::End),
        _ => None,
    }
}

impl App {
    /// Hover over the panel at a client-pixel point.
    pub(crate) fn overlay_hover<M: OverlayModel>(
        &mut self,
        x: i32,
        y: i32,
        hit: HitFn<M::Part>,
        model: ModelFn<M>,
    ) {
        let hit = self.ui.as_ref().and_then(|u| hit(u, x, y)).flatten();
        if let Some(m) = model(self)
            && update_hover(m, hit)
        {
            self.dirty_settings = true;
        }
    }

    /// A button press: a part is pressed and the pointer captured, a click on empty panel is swallowed and a
    /// click outside closes the overlay. Always consumed.
    pub(crate) fn overlay_press<M: OverlayModel>(
        &mut self,
        x: i32,
        y: i32,
        hit: HitFn<M::Part>,
        model: ModelFn<M>,
    ) -> bool {
        match self.ui.as_ref().and_then(|u| hit(u, x, y)) {
            None => {
                // A click outside dismisses the panel and does nothing else.
                self.ignore_next_up = true;
                self.close_settings();
            }
            Some(None) => self.ignore_next_up = true,
            Some(Some(part)) => {
                if let Some(m) = model(self) {
                    *m.pressed_mut() = Some(part);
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

    /// A button release: takes the pressed part and releases the capture. Returns the part and whether the
    /// pointer is still over it, or `None` when nothing was pressed.
    pub(crate) fn overlay_release<M: OverlayModel>(
        &mut self,
        x: i32,
        y: i32,
        hit: HitFn<M::Part>,
        model: ModelFn<M>,
    ) -> Option<(M::Part, bool)> {
        let part = model(self).and_then(|m| m.pressed_mut().take())?;
        // SAFETY: releasing our own capture.
        unsafe {
            let _ = ReleaseCapture();
        }
        let still_over = self.ui.as_ref().and_then(|u| hit(u, x, y)).flatten() == Some(part);
        Some((part, still_over))
    }

    /// The mouse capture was taken away: nothing is pressed any more.
    pub(crate) fn overlay_capture_lost<M: OverlayModel>(&mut self, model: ModelFn<M>) {
        if let Some(m) = model(self) {
            *m.pressed_mut() = None;
            self.dirty_settings = true;
        }
    }

    /// A wheel report: scrolls the panel when the mouse is over it. Returns whether it was over.
    pub(crate) fn overlay_wheel<M: OverlayModel>(
        &mut self,
        delta: i32,
        hit: HitFn<M::Part>,
        model: ModelFn<M>,
    ) -> bool {
        let (x, y) = self.mouse;
        let over = self.ui.as_ref().is_some_and(|u| hit(u, x, y).is_some());
        if over && let Some(m) = model(self) {
            m.wheel_scroll(wheel_offset(delta));
            self.dirty_settings = true;
            // Another part may now lie under the pointer, which did not move.
            let hot = self.ui.as_ref().and_then(|u| hit(u, x, y)).flatten();
            if let Some(m) = model(self) {
                update_hover(m, hot);
            }
        }
        over
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Model {
        hot: Option<u8>,
        pressed: Option<u8>,
    }

    impl OverlayModel for Model {
        type Part = u8;
        fn hot_mut(&mut self) -> &mut Option<u8> {
            &mut self.hot
        }
        fn pressed_mut(&mut self) -> &mut Option<u8> {
            &mut self.pressed
        }
        fn wheel_scroll(&mut self, _: f32) {}
    }

    #[test]
    fn hover_follows_the_pointer() {
        let mut m = Model::default();
        assert!(update_hover(&mut m, Some(1)));
        assert_eq!(m.hot, Some(1));
        assert!(!update_hover(&mut m, Some(1)), "no change, no redraw");
        assert!(update_hover(&mut m, None));
        assert_eq!(m.hot, None);
    }

    #[test]
    fn hover_is_frozen_while_a_press_is_held() {
        let mut m = Model {
            hot: Some(1),
            pressed: Some(1),
        };
        assert!(!update_hover(&mut m, Some(2)));
        assert_eq!(m.hot, Some(1));
    }

    #[test]
    fn a_wheel_notch_scrolls_one_step_against_its_sign() {
        assert_eq!(wheel_offset(120), -WHEEL_STEP);
        assert_eq!(wheel_offset(-120), WHEEL_STEP);
        assert_eq!(wheel_offset(30), -WHEEL_STEP / 4.0);
        let four: f32 = (0..4).map(|_| wheel_offset(30)).sum();
        assert_eq!(four, wheel_offset(120));
        assert_eq!(wheel_offset(0), 0.0);
    }

    #[test]
    fn navigation_keys_decode_to_panel_keys() {
        let plain = Mods::default();
        let shift = Mods {
            shift: true,
            ..Mods::default()
        };
        assert_eq!(
            nav_key(VK_TAB.0, plain),
            Some(PanelKey::Tab { backwards: false })
        );
        assert_eq!(
            nav_key(VK_TAB.0, shift),
            Some(PanelKey::Tab { backwards: true })
        );
        assert_eq!(nav_key(VK_LEFT.0, plain), Some(PanelKey::Left));
        assert_eq!(nav_key(VK_RIGHT.0, plain), Some(PanelKey::Right));
        assert_eq!(nav_key(VK_UP.0, plain), Some(PanelKey::Up));
        assert_eq!(nav_key(VK_DOWN.0, plain), Some(PanelKey::Down));
        assert_eq!(nav_key(VK_SPACE.0, plain), Some(PanelKey::Activate));
        assert_eq!(nav_key(VK_RETURN.0, plain), Some(PanelKey::Activate));
        assert_eq!(nav_key(VK_HOME.0, plain), None);
    }

    #[test]
    fn scroll_keys_decode() {
        assert_eq!(scroll_key(VK_PRIOR.0), Some(Scroll::Page(-1)));
        assert_eq!(scroll_key(VK_NEXT.0), Some(Scroll::Page(1)));
        assert_eq!(scroll_key(VK_HOME.0), Some(Scroll::Home));
        assert_eq!(scroll_key(VK_END.0), Some(Scroll::End));
        assert_eq!(scroll_key(VK_UP.0), None);
    }
}
