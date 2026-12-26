//! Keyboard focus on the bar controls.

use super::*;

/// Tab from the stop `current` of the `len` of the bar goes on to the transcript panel, which is
/// between the last stop and the first: past either end, and `backwards` with no ring.
fn leaves_the_bar(current: Option<usize>, len: usize, backwards: bool) -> bool {
    match (current, backwards) {
        (Some(i), false) => i + 1 == len,
        (Some(i), true) => i == 0,
        (None, _) => backwards,
    }
}

impl Inner {
    // ------------------------------------------------------------------ keyboard focus

    /// Takes the focus ring off the control that has it, of the bar or of the transcript panel.
    pub(crate) fn focus_clear(self: &Rc<Self>) {
        self.transcript_blur();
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

    /// Puts the focus ring on the first control of the bar, or going `backwards` on the last: the
    /// keys come from the transcript panel. False when the bar has none.
    pub(crate) fn focus_bar_end(self: &Rc<Self>, backwards: bool) -> bool {
        let order = self.layer.read(|m| m.bar.focus_order());
        let end = if backwards {
            order.last()
        } else {
            order.first()
        };
        let Some(&id) = end else { return false };
        self.focus_on(id);
        true
    }

    /// The focus ring on the control `id` of the bar.
    pub(crate) fn focus_on(self: &Rc<Self>, id: WidgetId) {
        self.focus_clear();
        self.s.borrow_mut().focus = Some(id);
        self.layer.with(|m| {
            if let Some(w) = m.bar.widget_mut(id) {
                w.focused = true;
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
        // The keys go to the transcript panel when it is on screen.
        if leaves_the_bar(current, order.len(), backwards) && self.transcript_enter(backwards) {
            return;
        }
        let next = match (current, backwards) {
            (None, false) => 0,
            (None, true) => order.len() - 1,
            (Some(i), false) => (i + 1) % order.len(),
            (Some(i), true) => (i + order.len() - 1) % order.len(),
        };
        self.focus_on(order[next]);
    }
}

#[cfg(test)]
mod tests;
