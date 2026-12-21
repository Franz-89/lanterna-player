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

use std::collections::HashMap;

use crate::a11y::uia::{ElemId, Info};

/// What a screen reader can observe about one element.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub id: ElemId,
    pub name: String,
    pub value: Option<f64>,
    pub text_value: Option<String>,
    pub selected: Option<bool>,
    pub expanded: Option<bool>,
    pub toggle: Option<bool>,
    pub enabled: bool,
    pub offscreen: bool,
}

impl Snapshot {
    pub fn of(id: ElemId, info: &Info) -> Snapshot {
        Snapshot {
            id,
            name: info.name.clone(),
            value: info.range.map(|r| r.value),
            text_value: info.value.clone(),
            selected: info.selected,
            expanded: info.expand_collapse,
            toggle: info.toggle,
            enabled: info.enabled,
            offscreen: info.offscreen,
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
    TextValue {
        id: ElemId,
        old: Option<String>,
        new: Option<String>,
    },
    Selected {
        id: ElemId,
        old: bool,
        new: bool,
    },
    Expanded {
        id: ElemId,
        old: bool,
        new: bool,
    },
    Toggle {
        id: ElemId,
        old: bool,
        new: bool,
    },
    Enabled {
        id: ElemId,
        old: bool,
        new: bool,
    },
    Offscreen {
        id: ElemId,
        old: bool,
        new: bool,
    },
}

/// True when the ordered list of bar/root children changed after an initial snapshot was recorded.
pub fn bar_structure_changed(before: &[Snapshot], after: &[Snapshot]) -> bool {
    !before.is_empty()
        && (before.len() != after.len() || before.iter().zip(after).any(|(a, b)| a.id != b.id))
}

/// Applies `now` against `baseline`. Always updates `baseline` so transitions right after a client
/// subscribes are detected; returns `(structure_changed, property_changes)` only when `listening`.
pub fn sync_baseline(
    baseline: &mut Vec<Snapshot>,
    now: Vec<Snapshot>,
    listening: bool,
) -> (bool, Vec<Change>) {
    let result = if listening {
        (
            bar_structure_changed(baseline, &now),
            changes(baseline, &now),
        )
    } else {
        (false, Vec::new())
    };
    *baseline = now;
    result
}

/// The changes between two snapshots, for the elements present in both.
pub fn changes(before: &[Snapshot], after: &[Snapshot]) -> Vec<Change> {
    let mut out = Vec::new();
    let before: HashMap<_, _> = before.iter().map(|b| (b.id, b)).collect();
    for now in after {
        let Some(was) = before.get(&now.id) else {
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
        if was.text_value != now.text_value {
            out.push(Change::TextValue {
                id: now.id,
                old: was.text_value.clone(),
                new: now.text_value.clone(),
            });
        }
        if let (Some(old), Some(new)) = (was.selected, now.selected)
            && old != new
        {
            out.push(Change::Selected {
                id: now.id,
                old,
                new,
            });
        }
        if let (Some(old), Some(new)) = (was.expanded, now.expanded)
            && old != new
        {
            out.push(Change::Expanded {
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
        if was.enabled != now.enabled {
            out.push(Change::Enabled {
                id: now.id,
                old: was.enabled,
                new: now.enabled,
            });
        }
        if was.offscreen != now.offscreen {
            out.push(Change::Offscreen {
                id: now.id,
                old: was.offscreen,
                new: now.offscreen,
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
