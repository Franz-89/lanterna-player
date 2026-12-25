//! Small helpers of the start screen: filling a thumbnail frame, row names and the hover and fade goals.

use super::*;

/// A picture of `width` by `height` scaled to cover `frame`, centred, keeping its proportions; what
/// sticks out of the frame is cropped when drawn.
pub(super) fn fill(frame: Rect, width: f32, height: f32) -> Rect {
    let (tw, th) = (width.max(1.0), height.max(1.0));
    let k = (frame.w / tw).max(frame.h / th);
    let (w, h) = (tw * k, th * k);
    Rect::new(
        frame.x + (frame.w - w) / 2.0,
        frame.y + (frame.h - h) / 2.0,
        w,
        h,
    )
}

/// What a screen reader says for a row: the file's name and how far in it is ("film.mkv, 42 %").
pub(super) fn row_name(entry: &RecentEntry) -> String {
    format!(
        "{}, {} %",
        recent_name(&entry.path),
        (progress(entry) * 100.0).round() as u32
    )
}

/// What choosing a row of Continue watching does.
pub(super) type OpenRecent = Rc<dyn Fn(RecentEntry)>;

/// A part of the start screen the pointer or the keyboard can reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Button,
    Row(usize),
}

/// The pointer is at `(x, y)`: the button lights up over it, and a row over it.
pub(super) fn hover_at(weak: &glib::WeakRef<Empty>, x: f32, y: f32) {
    let Some(this) = weak.upgrade() else { return };
    let part = this.part_at(x, y);
    let row = match part {
        Some(Part::Row(i)) => Some(i),
        _ => None,
    };
    if this.imp().hover_row.replace(row) != row {
        this.queue_draw();
    }
    set_goal(weak, if part == Some(Part::Button) { 1.0 } else { 0.0 });
}

/// Moves the hover amount towards `goal` over `theme::HOVER_ANIM`, from the frame clock.
pub(super) fn set_goal(weak: &glib::WeakRef<Empty>, goal: f32) {
    let Some(this) = weak.upgrade() else { return };
    let imp = this.imp();
    imp.hover_goal.set(goal);
    if imp.ticking.replace(true) {
        return;
    }
    imp.last_tick.set(None);
    this.add_tick_callback(|this, _| {
        let imp = this.imp();
        let now = Instant::now();
        let dt = imp
            .last_tick
            .replace(Some(now))
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        let step = dt / theme::HOVER_ANIM.as_secs_f32();
        let (v, goal) = (imp.hover.get(), imp.hover_goal.get());
        let v = if v < goal {
            (v + step).min(goal)
        } else {
            (v - step).max(goal)
        };
        imp.hover.set(v);
        this.queue_draw();
        if v == goal {
            imp.ticking.set(false);
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}
