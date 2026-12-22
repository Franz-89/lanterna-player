//! Where a position falls among the chapters, where a chapter jump goes and how a chapter is named
//! on screen. Shared by every platform's chapter keys, seek tooltip and on-screen message.

use super::is_generic_title;

/// How far past a chapter start a position still counts as inside it when a jump is chosen.
const JUMP_SLACK: f64 = 0.05;
/// How far past a chapter start a hovered time still counts as inside it.
const HOVER_SLACK: f64 = 0.001;
/// Going back further than this into a chapter restarts it instead of going to the previous one.
const RESTART_AFTER: f64 = 3.0;

/// The chapter containing `secs` (the last one starting at or before it), or `None` before the first.
pub fn index_at(starts: &[f64], secs: f64) -> Option<usize> {
    starts.iter().rposition(|&s| s <= secs + HOVER_SLACK)
}

/// The chapter playing at `position` (a hair early counts as inside), the first one before it starts;
/// `None` only when there are no chapters.
pub fn playing_at(starts: &[f64], position: f64) -> Option<usize> {
    if starts.is_empty() {
        return None;
    }
    Some(
        starts
            .iter()
            .rposition(|&s| s <= position + JUMP_SLACK)
            .unwrap_or(0),
    )
}

/// The chapter a next or previous jump from `position` goes to, or `None` when there is none (after
/// the last chapter, or no chapters). Going back more than 3 s into a chapter restarts it.
pub fn step_target(starts: &[f64], position: f64, forward: bool) -> Option<usize> {
    if starts.is_empty() {
        return None;
    }
    let current = playing_at(starts, position)?;
    if forward {
        return (current + 1 < starts.len()).then_some(current + 1);
    }
    if position - starts[current] > RESTART_AFTER {
        Some(current)
    } else {
        Some(current.saturating_sub(1))
    }
}

/// The title to show for a chapter as it is, trimmed; `None` when it says nothing (empty, a
/// timestamp, a numbered label), so the caller shows "Chapter N" instead.
pub fn shown_title(title: &str) -> Option<&str> {
    let trimmed = title.trim();
    (!is_generic_title(trimmed)).then_some(trimmed)
}

#[cfg(test)]
mod tests;
