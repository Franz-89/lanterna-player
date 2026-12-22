//! Undo and redo. A drag of one slider is one step: `begin`, many `set`, one `commit`.

use super::adjustments::Adjustments;

/// Most steps kept for undo; the oldest are dropped first.
pub const MAX_STEPS: usize = 200;

#[derive(Clone, Debug, Default)]
pub struct History {
    present: Adjustments,
    undo: Vec<Adjustments>,
    redo: Vec<Adjustments>,
    /// The value when the open drag began.
    pending: Option<Adjustments>,
}

impl History {
    pub fn new(initial: Adjustments) -> Self {
        Self {
            present: initial.clamped(),
            ..Self::default()
        }
    }

    pub fn current(&self) -> &Adjustments {
        &self.present
    }

    pub fn can_undo(&self) -> bool {
        self.pending.is_some() || !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        self.pending.is_none() && !self.redo.is_empty()
    }

    /// A drag starts: what follows until `commit` is one step.
    pub fn begin(&mut self) {
        if self.pending.is_none() {
            self.pending = Some(self.present.clone());
        }
    }

    /// The live value during a drag (a drag that was not begun begins here).
    pub fn set(&mut self, value: Adjustments) {
        self.begin();
        self.present = value.clamped();
    }

    /// The drag ends. A step is recorded only when the value is not the one it began with.
    pub fn commit(&mut self) {
        if let Some(before) = self.pending.take()
            && before != self.present
        {
            self.record(before);
        }
    }

    /// The drag is dropped: the value it began with comes back.
    pub fn cancel(&mut self) {
        if let Some(before) = self.pending.take() {
            self.present = before;
        }
    }

    /// One change that is a step by itself (a button, a toggle).
    pub fn change(&mut self, value: Adjustments) {
        self.commit();
        self.begin();
        self.set(value);
        self.commit();
    }

    /// Back one step; an open drag is dropped instead.
    pub fn undo(&mut self) -> bool {
        if self.pending.is_some() {
            self.cancel();
            return true;
        }
        let Some(before) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.present, before));
        true
    }

    pub fn redo(&mut self) -> bool {
        self.commit();
        let Some(after) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.present, after));
        true
    }

    /// Everything back to the default, as one step that can be undone.
    pub fn reset(&mut self) {
        self.change(Adjustments::default());
    }

    fn record(&mut self, before: Adjustments) {
        self.undo.push(before);
        if self.undo.len() > MAX_STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
}
