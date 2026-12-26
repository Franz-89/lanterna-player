//! The panel that converts files. Its model and the session behind it are the core's; this keeps
//! the session while the panel is open or closed, draws the panel and decides what needs no
//! window. `ui.rs` is what the window does.

use std::path::{Path, PathBuf};
use std::time::Instant;

use lanterna_core::convert::{Kind, Session, input_formats};
pub use lanterna_core::panels::convert::*;
use lanterna_core::panels::viewport_height;

use super::panel::{Frame, frame, highlight};
use crate::cast::SleepGuard;
use crate::controls::layout::Rect;
use crate::draw::paint::{Align, Font, Painter};
use crate::i18n;
use crate::theme::{self, Color};

#[cfg(test)]
pub(crate) mod tests;
pub(crate) mod ui;

/// What the window keeps of the conversion. The session is made when the panel is first opened.
#[derive(Default)]
pub(crate) struct ConvertState {
    session: Option<Session>,
    /// Held while a batch runs.
    awake: Option<SleepGuard>,
    /// When the session was last taken in.
    drawn: Option<Instant>,
    /// A wake-up waits for the next frame.
    waiting: bool,
    /// The question about closing during a batch is on screen.
    asking: bool,
    /// The user agreed to stop the batch and close.
    agreed: bool,
    /// The panel was opened on the start screen, whose button takes the focus back.
    from_start: bool,
    /// The drop target of the window: it reads what a drag carries only while the panel is open.
    drops: Option<gtk::DropTarget>,
    /// The open file and its sound track as last told to the session.
    sound: (Option<String>, Option<i64>),
}

/// What a request to close the window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseStep {
    Close,
    /// The question is already on screen.
    Wait,
    Ask,
}

fn close_step(busy: bool, agreed: bool, asking: bool) -> CloseStep {
    match (busy && !agreed, asking) {
        (false, _) => CloseStep::Close,
        (true, true) => CloseStep::Wait,
        (true, false) => CloseStep::Ask,
    }
}

/// What "Show in folder" shows.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Reveal {
    /// The file, selected in its folder.
    File(PathBuf),
    /// The nearest folder that is still there.
    Folder(PathBuf),
}

/// What can be shown of the new file `file`; it asks the disk.
fn reveal_target(
    file: &Path,
    exists: impl Fn(&Path) -> bool,
    is_dir: impl Fn(&Path) -> bool,
) -> Option<Reveal> {
    if exists(file) {
        return Some(Reveal::File(file.to_path_buf()));
    }
    file.ancestors()
        .skip(1)
        .find(|dir| is_dir(dir))
        .map(|dir| Reveal::Folder(dir.to_path_buf()))
}

/// The file types of the picker of files to add, in order: all that can be converted (the
/// default), then one per kind.
fn picker_types() -> Vec<(&'static str, Vec<&'static str>)> {
    let kinds = input_formats();
    let every = kinds
        .iter()
        .flat_map(|k| k.extensions.iter().copied())
        .collect();
    let mut types = vec![(i18n::media_files(), every)];
    types.extend(kinds.iter().map(|k| {
        (
            i18n::text_named(k.label_key).unwrap_or(k.label_key),
            k.extensions.to_vec(),
        )
    }));
    types
}

/// Height of the name of a failed file; the reason stands under it.
const NAME_H: f32 = 21.0;
const FAILURE_RADIUS: f32 = 6.0;

pub fn draw(c: &ConvertPanel, p: &Painter) {
    let header = Frame {
        title: c.title(),
        close_bg: highlight(c.hot, c.pressed, Part::Close),
        close_focused: c.focus_visible && c.focus == Part::Close,
        height: c.height,
        max_scroll: c.max_scroll(),
        scroll: c.scroll,
    };
    frame(p, header, || draw_content(c, p));
}

/// The rectangle around the qualities of `kind` when they stand side by side: they are one control.
fn segmented(parts: &[PartView], kind: Kind) -> Option<Rect> {
    let mut of_kind = parts
        .iter()
        .filter(|p| matches!(p.part, Part::Quality(k, _) if k == kind));
    let first = of_kind.next()?.rect;
    let mut right = first.right();
    for part in of_kind {
        if part.rect.y != first.y {
            return None;
        }
        right = right.max(part.rect.right());
    }
    Some(Rect::new(first.x, first.y, right - first.x, first.h))
}

fn draw_content(c: &ConvertPanel, p: &Painter) {
    let shown = Rect::new(
        0.0,
        theme::SETTINGS_HEADER_H,
        theme::SETTINGS_W,
        viewport_height(c.height),
    );
    for block in c.blocks() {
        let r = block.rect;
        // A long list of failures is not laid out where it is not seen.
        if r.bottom() < shown.y || r.y > shown.bottom() {
            continue;
        }
        match block.kind {
            BlockKind::Heading => p.text(&block.text, r, Align::Left, Font::BODY, theme::WARM),
            BlockKind::Line => p.text(&block.text, r, Align::Left, Font::BODY, theme::TEXT_DIM),
            BlockKind::Path => {
                let path = cut_path(&block.text, |s| p.measure(s, Font::NOTE) <= r.w);
                p.text(&path, r, Align::Left, Font::NOTE, theme::TEXT_DIM);
            }
            BlockKind::Note => p.text_wrapped(&block.text, r, Font::NOTE, theme::TEXT_DIM),
            BlockKind::Warning => {
                p.text_wrapped(&block.text, r, Font::NOTE, theme::NOTICE_WARNING);
            }
            BlockKind::Progress(share) => {
                let radius = r.h / 2.0;
                p.fill_rrect(r, radius, theme::SLIDER_REST);
                let done = r.w * share.clamp(0.0, 1.0);
                if done > 0.0 {
                    p.fill_rrect(Rect::new(r.x, r.y, done.max(r.h), r.h), radius, theme::WARM);
                }
            }
        }
    }
    let parts = c.parts();
    let joined: Vec<Kind> = [Kind::Audio, Kind::Picture, Kind::Video]
        .into_iter()
        .filter(|&kind| {
            let around = segmented(&parts, kind);
            if let Some(around) = around {
                draw_control_frame(p, around);
            }
            around.is_some()
        })
        .collect();
    for part in parts.iter().filter(|part| part.part != Part::Close) {
        if part.rect.bottom() < shown.y || part.rect.y > shown.bottom() {
            continue;
        }
        let in_row = matches!(part.part, Part::Quality(kind, _) if joined.contains(&kind));
        draw_part(c, p, part, in_row);
    }
}

fn draw_control_frame(p: &Painter, r: Rect) {
    let radius = theme::CONTROL_RADIUS;
    p.fill_rrect(r, radius, theme::BUTTON_BG);
    p.stroke_rrect(r, radius, p.hairline, theme::BUTTON_BORDER);
    p.stroke_rrect(r.inflate(-1.0, -1.0), radius - 1.0, 1.0, Color::black(0.15));
}

fn draw_part(c: &ConvertPanel, p: &Painter, part: &PartView, in_row: bool) {
    let r = part.rect;
    let focused = c.focus_visible && c.focus == part.part;
    let radius = theme::CONTROL_RADIUS;
    if let Part::Failure(_) = part.part {
        // A list item: nothing happens on a click, so it does not light up.
        p.text(
            &part.text,
            Rect::new(r.x, r.y, r.w, NAME_H),
            Align::Left,
            Font::BODY,
            theme::TEXT,
        );
        p.text_wrapped(
            &part.detail,
            Rect::new(r.x, r.y + NAME_H, r.w, (r.h - NAME_H).max(0.0)),
            Font::NOTE,
            theme::TEXT_DIM,
        );
        if focused {
            // Wider than the text, and inside the row so that the clip does not cut it.
            p.focus(r.inflate(3.0, -4.0), FAILURE_RADIUS);
        }
        return;
    }
    let hovered = highlight(c.hot, c.pressed, part.part).filter(|_| part.enabled);
    // A choice of several shows which one is taken; a button the panel waits for is raised.
    let raised = match part.selected {
        Some(selected) => selected,
        None => part.primary && part.enabled,
    };
    let face = r.inflate(-3.0, -3.0);
    let corner = radius - 3.0;
    if !in_row {
        draw_control_frame(p, r);
    }
    if raised {
        let under = Rect {
            y: face.y + 1.5,
            ..face
        };
        p.fill_rrect(under, corner, Color::black(0.30));
        p.fill_rrect(face, corner, theme::SELECTED_BG);
        p.wash(face, corner, theme::GLASS_LIGHT);
        p.rim(face, corner);
    }
    if let Some(bg) = hovered {
        p.fill_rrect(face, corner, bg);
    }
    if part.primary && part.enabled {
        p.stroke_rrect(r, radius, 1.5, theme::WARM);
    }
    if focused {
        if in_row {
            p.focus(face.inflate(-3.0, -3.0), corner);
        } else {
            p.focus(r, radius);
        }
    }
    let color = if !part.enabled {
        theme::ICON_DISABLED
    } else if part.selected == Some(false) && !part.primary {
        theme::TEXT_DIM
    } else {
        theme::TEXT
    };
    p.text(
        &part.text,
        r.inflate(-4.0, 0.0),
        Align::Center,
        Font::BUTTON,
        color,
    );
}
