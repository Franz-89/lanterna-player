//! The tooltips of the bar buttons and of the two times: they show once the pointer has rested on
//! the control for `BAR_TOOLTIP_DELAY`, as "Name (key)" when the action has a key. The words are core's.

use crate::app::state::{Drag, Inner, alive};
use crate::controls::layer::Tooltip;
use crate::controls::layout::WidgetId;
use crate::input::{KeyScope, text_of};
use crate::theme;
use adw::prelude::*;
use gtk::glib;
use lanterna_core::input::Platform;
use std::rc::Rc;

impl Inner {
    /// The tooltip text of `id` now (the volume shows its percentage, a button above the bar what a
    /// screen reader adds to its name).
    fn bar_tooltip_text(&self, id: WidgetId) -> Option<String> {
        if id.is_prompt() {
            return self
                .layer
                .read(|m| m.bar.prompt(id).and_then(|p| p.help()).map(str::to_owned));
        }
        let facts = self.bar_facts();
        if id == WidgetId::Volume {
            let volume = self
                .cast_bar_overrides()
                .map_or(self.controller.state().volume, |t| t.volume);
            let value = if facts.muted { 0.0 } else { volume };
            return Some(format!("{value:.0} %"));
        }
        let scope = KeyScope::for_state(self.s.borrow().wanted, self.profile());
        facts.tooltip(id, Platform::Linux, scope, &text_of)
    }

    /// The control a tooltip may be going to describe: the one under the pointer, or a disabled one
    /// there. Nothing while a drag, a press, a menu or a panel has the pointer.
    fn bar_tooltip_wanted(&self) -> Option<WidgetId> {
        let (hot, mouse) = {
            let s = self.s.borrow();
            // The buttons above the bar are there while the bar is hidden.
            if (!s.controls_visible && !s.hot.is_some_and(WidgetId::is_prompt))
                || s.mouse.is_none()
                || s.drag != Drag::None
                || s.pressed.is_some()
                || s.popover_open
                || (s.panel_open && !self.editing())
                || s.hot == Some(WidgetId::Seek)
            {
                return None;
            }
            (s.hot, s.mouse)
        };
        let (bx, by) = mouse.map(|(x, y)| self.to_bar(x, y))?;
        hot.or_else(|| self.layer.read(|m| m.bar.disabled_hit(bx, by)))
            .filter(|id| self.bar_tooltip_text(*id).is_some())
    }

    /// Forgets the button the tooltip was for and stops its delay.
    pub(crate) fn reset_bar_tooltip(&self) {
        let mut s = self.s.borrow_mut();
        s.bar_tooltip_candidate = None;
        s.bar_tooltip_for = None;
        if let Some(timer) = s.bar_tooltip_timer.take() {
            timer.remove();
        }
    }

    /// Follows the pointer: a new candidate restarts the delay and takes the old tooltip away.
    pub(crate) fn sync_bar_tooltip(self: &Rc<Self>) {
        let candidate = self.bar_tooltip_wanted();
        {
            let mut s = self.s.borrow_mut();
            if candidate == s.bar_tooltip_candidate {
                return;
            }
            s.bar_tooltip_candidate = candidate;
            s.bar_tooltip_for = None;
            if let Some(timer) = s.bar_tooltip_timer.take() {
                timer.remove();
            }
        }
        if candidate.is_none() {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(theme::BAR_TOOLTIP_DELAY, move || {
            alive(&weak, |i| {
                {
                    let mut s = i.s.borrow_mut();
                    s.bar_tooltip_timer = None;
                    s.bar_tooltip_for = s.bar_tooltip_candidate;
                }
                i.update_tooltip();
            })
        });
        self.s.borrow_mut().bar_tooltip_timer = Some(id);
    }

    /// Shows the tooltip of the button whose delay has passed; false when there is none.
    pub(super) fn show_button_tooltip(self: &Rc<Self>) -> bool {
        let Some(id) = self
            .s
            .borrow()
            .bar_tooltip_for
            .filter(|_| self.bar_tooltip_wanted().is_some())
        else {
            return false;
        };
        let Some(text) = self.bar_tooltip_text(id) else {
            return false;
        };
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        let anchor_x = self.layer.read(|m| {
            m.bar
                .widget(id)
                .filter(|widget| widget.visible)
                .map(|widget| m.bar_rect(w, h).x + widget.rect.center().0)
        });
        let Some(anchor_x) = anchor_x else {
            return false;
        };
        self.s.borrow_mut().tooltip_visible = true;
        self.layer.with(|m| {
            m.tooltip = Some(Tooltip {
                text,
                chapter: None,
                anchor_x,
                prompt: id.is_prompt().then_some(id),
                with_thumb: false,
                thumb: None,
                aspect: 1.0,
            });
        });
        self.layer.queue_draw();
        true
    }
}
