//! Keyboard focus on the bar controls.

use super::*;

impl Inner {
    // ------------------------------------------------------------------ keyboard focus

    /// Takes the focus ring off the control that has it.
    pub(crate) fn focus_clear(self: &Rc<Self>) {
        let Some(id) = self.s.borrow_mut().focus.take() else {
            return;
        };
        self.layer.with(|m| {
            if let Some(w) = m.bar.widget_mut(id) {
                w.focused = false;
            }
        });
        self.layer.queue_draw();
        self.sync_volume_expand();
    }

    /// Tab and Shift+Tab: the focus ring moves along the controls of the bar.
    pub(super) fn move_focus(self: &Rc<Self>, backwards: bool) {
        // Keyboard navigation: the controls are described to a screen reader from now on.
        self.layer.start_a11y();
        let order = self.layer.read(|m| m.bar.focus_order());
        if order.is_empty() {
            return;
        }
        let current = self
            .s
            .borrow()
            .focus
            .and_then(|f| order.iter().position(|id| *id == f));
        let next = match (current, backwards) {
            (None, false) => 0,
            (None, true) => order.len() - 1,
            (Some(i), false) => (i + 1) % order.len(),
            (Some(i), true) => (i + order.len() - 1) % order.len(),
        };
        self.focus_clear();
        self.s.borrow_mut().focus = Some(order[next]);
        self.layer.with(|m| {
            if let Some(w) = m.bar.widget_mut(order[next]) {
                w.focused = true;
            }
        });
        self.layer.queue_draw();
        self.sync_volume_expand();
    }
}
