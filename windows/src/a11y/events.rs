//! Deciding which UI Automation events a change of the interface raises. Pure logic: the
//! application takes snapshots of the exposed elements and of the on-screen messages, this
//! module says which events follow, and `a11y/uia.rs` raises them.
//!
//! - A changed name raises a name property change.
//! - A changed slider value raises a range-value property change, but only when the whole
//!   number changes, so a seek bar ticking every fraction of a second does not flood the client.
//! - A changed toggle state raises a toggle-state property change.
//! - An on-screen message raises a notification (the screen reader's live region), with the
//!   same priority the macOS app gives its announcements: medium, meaning "wait for what is
//!   being said, do not cut it off", which is the queued, non-interrupting processing mode.

use crate::a11y::uia::{ElemId, Info};

/// What a screen reader can observe about one element.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub id: ElemId,
    pub name: String,
    pub value: Option<f64>,
    pub toggle: Option<bool>,
}

impl Snapshot {
    pub fn of(id: ElemId, info: &Info) -> Snapshot {
        Snapshot {
            id,
            name: info.name.clone(),
            value: info.range.map(|r| r.value),
            toggle: info.toggle,
        }
    }
}

/// A property of an element that changed.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Name {
        id: ElemId,
        old: String,
        new: String,
    },
    Value {
        id: ElemId,
        old: f64,
        new: f64,
    },
    Toggle {
        id: ElemId,
        old: bool,
        new: bool,
    },
}

/// The changes between two snapshots, for the elements present in both.
pub fn changes(before: &[Snapshot], after: &[Snapshot]) -> Vec<Change> {
    let mut out = Vec::new();
    for now in after {
        let Some(was) = before.iter().find(|b| b.id == now.id) else {
            continue;
        };
        if was.name != now.name {
            out.push(Change::Name {
                id: now.id,
                old: was.name.clone(),
                new: now.name.clone(),
            });
        }
        if let (Some(old), Some(new)) = (was.value, now.value)
            && old.round() != new.round()
        {
            out.push(Change::Value {
                id: now.id,
                old,
                new,
            });
        }
        if let (Some(old), Some(new)) = (was.toggle, now.toggle)
            && old != new
        {
            out.push(Change::Toggle {
                id: now.id,
                old,
                new,
            });
        }
    }
    out
}

/// How a screen reader should queue a notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Processing {
    /// Read every message in turn, after what is being read (macOS "medium" priority).
    Queued,
}

/// A message for the screen reader's live region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub text: String,
    pub processing: Processing,
}

/// The notification for an on-screen message; none for an empty one.
pub fn osd_notification(text: &str) -> Option<Notification> {
    let text = text.trim();
    (!text.is_empty()).then(|| Notification {
        text: text.to_string(),
        processing: Processing::Queued,
    })
}

#[cfg(test)]
mod tests;
