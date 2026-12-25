//! The pointer on the settings and about panels.

use super::*;

/// Moves a panel's hover to `next`; true when it changed. A pressed pointer keeps the hover where it is.
fn update_hot<T: Copy + PartialEq>(hot: &mut Option<T>, next: Option<T>, pressed: bool) -> bool {
    !pressed && std::mem::replace(hot, next) != next
}

impl Inner {
    // ------------------------------------------------------------------ pointer

    /// What lies under a point of the layer while a panel is open: `None` outside the panel, the part
    /// (if any) inside it.
    fn panel_hit(&self, x: f32, y: f32) -> Option<Option<PanelPart>> {
        if !self.panel_open() {
            return None;
        }
        let at = self.panel_at();
        if !at.contains(x, y) {
            return None;
        }
        let (lx, ly) = (x - at.x, y - at.y);
        Some(self.layer.read(|m| match &m.panel {
            Some(Panel::Settings(s)) => s.hit(lx, ly).map(PanelPart::Settings),
            Some(Panel::About(a)) => a.hit(lx, ly).map(PanelPart::About),
            Some(Panel::Shortcuts(s)) => s.hit(lx, ly).map(PanelPart::Shortcuts),
            Some(Panel::Playlist(l)) => l.hit(lx, ly).map(PanelPart::Playlist),
            Some(Panel::Gear(g)) => g.hit(lx, ly).map(PanelPart::Gear),
            Some(Panel::Convert(c)) => c.hit(lx, ly).map(PanelPart::Convert),
            Some(Panel::Edit(_)) | None => None,
        }))
    }

    /// Hover over the panel; true while the pointer is on it.
    pub(crate) fn panel_hover(self: &Rc<Self>, x: f32, y: f32) -> bool {
        if !self.panel_open() {
            return false;
        }
        if self.editing() {
            return self.edit_hover(x, y);
        }
        let hit = self.panel_hit(x, y);
        let hot = hit.flatten();
        let pressed = self.s.borrow().panel_pressed.is_some();
        let changed = self.layer.with(|m| match &mut m.panel {
            Some(Panel::Settings(s)) => {
                let new = match hot {
                    Some(PanelPart::Settings(p)) => Some(p),
                    _ => None,
                };
                update_hot(&mut s.hot, new, pressed)
            }
            Some(Panel::About(a)) => {
                let new = match hot {
                    Some(PanelPart::About(p)) => Some(p),
                    _ => None,
                };
                update_hot(&mut a.hot, new, pressed)
            }
            Some(Panel::Shortcuts(s)) => {
                let new = match hot {
                    Some(PanelPart::Shortcuts(p)) => Some(p),
                    _ => None,
                };
                update_hot(&mut s.hot, new, pressed)
            }
            Some(Panel::Playlist(l)) => {
                let new = match hot {
                    Some(PanelPart::Playlist(p)) => Some(p),
                    _ => None,
                };
                update_hot(&mut l.hot, new, pressed)
            }
            Some(Panel::Gear(g)) => {
                let new = match hot {
                    Some(PanelPart::Gear(p)) => Some(p),
                    _ => None,
                };
                update_hot(&mut g.hot, new, pressed)
            }
            Some(Panel::Convert(c)) => {
                let new = match hot {
                    Some(PanelPart::Convert(p)) => Some(p),
                    _ => None,
                };
                update_hot(&mut c.hot, new, pressed)
            }
            Some(Panel::Edit(_)) | None => false,
        });
        if changed {
            self.layer.queue_draw();
        }
        hit.is_some()
    }

    /// The pointer left the window: nothing of the panel is hot any more.
    pub(crate) fn panel_hover_clear(self: &Rc<Self>) {
        self.edit_pointer_left();
        self.layer.with(|m| match &mut m.panel {
            Some(Panel::Settings(s)) => s.hot = None,
            Some(Panel::About(a)) => a.hot = None,
            Some(Panel::Shortcuts(s)) => s.hot = None,
            Some(Panel::Playlist(l)) => l.hot = None,
            Some(Panel::Gear(g)) => g.hot = None,
            Some(Panel::Convert(c)) => c.hot = None,
            Some(Panel::Edit(_)) | None => {}
        });
        self.layer.queue_draw();
    }

    /// A press while a panel is open. Returns true when it belonged to the panel (or closed it).
    pub(crate) fn panel_press(self: &Rc<Self>, gesture: &gtk::GestureDrag, x: f32, y: f32) -> bool {
        if !self.panel_open() {
            return false;
        }
        if self.editing() {
            return self.edit_press(gesture, x, y);
        }
        match self.panel_hit(x, y) {
            None => {
                // The header bar keeps its buttons; a click anywhere else only dismisses the panel.
                if self.on_header(f64::from(x), f64::from(y)) {
                    return false;
                }
                gesture.set_state(gtk::EventSequenceState::Claimed);
                self.cancel_click();
                self.close_panel();
            }
            Some(None) => {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                self.cancel_click();
            }
            Some(Some(part)) => {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                self.cancel_click();
                self.s.borrow_mut().panel_pressed = Some(part);
                self.set_panel_pressed(Some(part));
            }
        }
        true
    }

    fn set_panel_pressed(&self, part: Option<PanelPart>) {
        self.layer.with(|m| match (&mut m.panel, part) {
            (Some(Panel::Settings(s)), Some(PanelPart::Settings(p))) => s.pressed = Some(p),
            (Some(Panel::Settings(s)), None) => s.pressed = None,
            (Some(Panel::About(a)), Some(PanelPart::About(p))) => a.pressed = Some(p),
            (Some(Panel::About(a)), None) => a.pressed = None,
            (Some(Panel::Shortcuts(s)), Some(PanelPart::Shortcuts(p))) => s.pressed = Some(p),
            (Some(Panel::Shortcuts(s)), None) => s.pressed = None,
            (Some(Panel::Playlist(l)), Some(PanelPart::Playlist(p))) => {
                l.pressed = Some(p);
                // The keyboard ring goes away while the pointer is in use.
                l.focus_visible = false;
            }
            (Some(Panel::Playlist(l)), None) => l.pressed = None,
            (Some(Panel::Gear(g)), Some(PanelPart::Gear(p))) => {
                g.pressed = Some(p);
                // The keyboard ring goes away while the pointer is in use.
                g.focus_visible = false;
            }
            (Some(Panel::Gear(g)), None) => g.pressed = None,
            (Some(Panel::Convert(c)), Some(PanelPart::Convert(p))) => c.pressed = Some(p),
            (Some(Panel::Convert(c)), None) => c.pressed = None,
            _ => {}
        });
        self.layer.queue_draw();
    }

    /// The button went up (or the gesture ended). Returns true when it finished a press on the panel.
    pub(crate) fn panel_release(self: &Rc<Self>, x: f32, y: f32) -> bool {
        if self.edit_release(x, y) {
            return true;
        }
        let Some(part) = self.s.borrow_mut().panel_pressed.take() else {
            return false;
        };
        self.set_panel_pressed(None);
        if self.panel_hit(x, y) == Some(Some(part)) {
            self.panel_click(part);
        }
        true
    }

    /// The press was cancelled: nothing is pressed any more.
    pub(crate) fn panel_cancel(self: &Rc<Self>) {
        self.edit_cancel();
        if self.s.borrow_mut().panel_pressed.take().is_some() {
            self.set_panel_pressed(None);
        }
    }

    fn panel_click(self: &Rc<Self>, part: PanelPart) {
        match part {
            PanelPart::Settings(p) => {
                let outcome = self.layer.with(|m| match &mut m.panel {
                    Some(Panel::Settings(s)) => s.click(p),
                    _ => settings::Outcome::None,
                });
                self.settings_outcome(outcome);
            }
            PanelPart::About(p) => {
                let outcome = self.layer.with(|m| match &mut m.panel {
                    Some(Panel::About(a)) => a.click(p),
                    _ => about::Outcome::None,
                });
                self.about_outcome(outcome);
            }
            PanelPart::Shortcuts(p) => {
                let outcome = self.layer.with(|m| match &mut m.panel {
                    Some(Panel::Shortcuts(s)) => s.click(p),
                    _ => shortcuts::Outcome::None,
                });
                self.shortcuts_outcome(outcome);
            }
            PanelPart::Playlist(p) => {
                let outcome = self.layer.with(|m| match &mut m.panel {
                    Some(Panel::Playlist(l)) => l.click(p),
                    _ => playlist::Outcome::None,
                });
                self.playlist_outcome(outcome);
            }
            PanelPart::Gear(p) => self.gear_click(p),
            PanelPart::Convert(p) => {
                let outcome = self.layer.with(|m| match &mut m.panel {
                    Some(Panel::Convert(c)) => c.click(p),
                    _ => convert::Outcome::None,
                });
                self.convert_outcome(outcome);
            }
        }
        self.layer.queue_draw();
    }

    /// The wheel over the panel scrolls it. Returns true when it was used.
    pub(crate) fn panel_wheel(self: &Rc<Self>, delta: f64) -> bool {
        if !self.panel_open() {
            return false;
        }
        if self.editing() {
            return self.edit_wheel(delta);
        }
        let Some((x, y)) = self.s.borrow().mouse else {
            return false;
        };
        if self.panel_hit(x, y).is_none() {
            return false;
        }
        let by = delta as f32 * WHEEL_STEP;
        self.layer.with(|m| match &mut m.panel {
            Some(Panel::Settings(s)) => s.scroll_by(by),
            Some(Panel::About(a)) => a.scroll_by(by),
            Some(Panel::Shortcuts(s)) => s.scroll_by(by),
            Some(Panel::Playlist(l)) => l.scroll_by(by),
            Some(Panel::Gear(g)) => g.scroll_by(by),
            Some(Panel::Convert(c)) => c.scroll_by(by),
            Some(Panel::Edit(_)) | None => {}
        });
        self.layer.queue_draw();
        // Another part may now lie under the pointer, which did not move.
        self.panel_hover(x, y);
        true
    }
}
