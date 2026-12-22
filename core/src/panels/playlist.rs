//! The playlist panel: the files of the open file's playlist in playing order, the current one marked, with a close
//! button. The keyboard moves a selection; Enter plays it.

use std::ops::Range;
use std::path::{Path, PathBuf};

use super::{clamp_scroll, close_rect};
use crate::controls::Rect;
use crate::controls::sizes::{SETTINGS_HEADER_H, SETTINGS_INSET, SETTINGS_PAD, SETTINGS_W};
use crate::library::series::playlist_label;
use crate::media::address;

/// Height of one row of the list.
const ROW_H: f32 = 34.0;

/// A clickable part of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Close,
    File(usize),
}

/// Keys the panel reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKey {
    Line(isize),
    Page(isize),
    Home,
    End,
    Tab { backwards: bool },
    Activate,
}

/// What a click or a key asks of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    None,
    Close,
    /// Play this row.
    Play(usize),
}

pub struct PlaylistPanel {
    pub width: f32,
    pub height: f32,
    paths: Vec<PathBuf>,
    names: Vec<String>,
    /// The row that is playing.
    pub current: usize,
    /// The row the keyboard is on (it only moves with the keys; Enter plays it).
    selection: usize,
    pub focus: Part,
    pub focus_visible: bool,
    pub hot: Option<Part>,
    pub pressed: Option<Part>,
    pub scroll: f32,
}

impl PlaylistPanel {
    pub fn new(width: f32, height: f32, paths: Vec<PathBuf>, current: usize) -> PlaylistPanel {
        let mut panel = PlaylistPanel {
            width,
            height,
            paths: Vec::new(),
            names: Vec::new(),
            current: 0,
            selection: 0,
            focus: Part::Close,
            focus_visible: false,
            hot: None,
            pressed: None,
            scroll: 0.0,
        };
        panel.replace(paths, current);
        panel
    }

    /// Shows another list or another current file. Returns true when anything changed.
    pub fn replace(&mut self, paths: Vec<PathBuf>, current: usize) -> bool {
        let current = current.min(paths.len().saturating_sub(1));
        if self.paths == paths && self.current == current {
            return false;
        }
        self.names = paths
            .iter()
            .map(|p| {
                // An address shows its display name only: its query or user info is no title.
                if address::from_path(p).is_some() {
                    return address::display_name(p);
                }
                // An episode reads "S01E04 · Title"; any other file shows its name.
                playlist_label(p).unwrap_or_else(|| address::display_name(p))
            })
            .collect();
        self.paths = paths;
        self.current = current;
        self.selection = current;
        if self.focus != Part::Close || !self.focus_visible {
            self.focus = if self.paths.is_empty() {
                Part::Close
            } else {
                Part::File(current)
            };
        }
        self.hot = None;
        // A click that began in the previous order must not play a different file on release.
        self.pressed = self.pressed.filter(|p| *p == Part::Close);
        self.reveal_selection();
        true
    }

    /// Width of the panel in a window `client_w` wide: the usual side panel width, less the room
    /// the insets take when the window is narrower (the compact audio window).
    pub fn width_for(client_w: f32) -> f32 {
        SETTINGS_W.min((client_w - 2.0 * SETTINGS_INSET).max(0.0))
    }

    /// The window changed size: the rows follow the new width and height.
    pub fn set_size(&mut self, width: f32, height: f32) {
        if width != self.width || height != self.height {
            self.width = width;
            self.height = height;
            self.reveal_selection();
        }
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn path(&self, index: usize) -> Option<&Path> {
        self.paths.get(index).map(PathBuf::as_path)
    }

    pub fn close_rect(&self) -> Rect {
        close_rect(self.width)
    }

    pub fn list_rect(&self) -> Rect {
        let pad = SETTINGS_PAD;
        let top = SETTINGS_HEADER_H;
        Rect::new(
            pad,
            top,
            (self.width - 2.0 * pad).max(0.0),
            (self.height - top - 12.0).max(0.0),
        )
    }

    pub fn row_rect(&self, index: usize) -> Rect {
        let list = self.list_rect();
        Rect::new(
            list.x,
            list.y + index as f32 * ROW_H - self.scroll,
            list.w,
            ROW_H,
        )
    }

    /// The rows the accessibility tree describes: the visible ones with `margin` rows on each side
    /// (so a screen reader can step a little past the edge), the playing one and the one with the
    /// keyboard focus. A folder of thousands of files would otherwise make thousands of objects.
    pub fn described_rows(&self, margin: usize) -> Vec<usize> {
        let len = self.paths.len();
        let list = self.list_rect();
        let first = (self.scroll.max(0.0) / ROW_H) as usize;
        let last = ((self.scroll.max(0.0) + list.h) / ROW_H) as usize;
        let mut rows: Vec<usize> = (first.saturating_sub(margin)..=last.saturating_add(margin))
            .filter(|i| *i < len)
            .collect();
        let focused = match self.focus {
            Part::File(i) if self.focus_visible => Some(i),
            _ => None,
        };
        for extra in [Some(self.current), focused].into_iter().flatten() {
            if extra < len && !rows.contains(&extra) {
                rows.push(extra);
            }
        }
        rows.sort_unstable();
        rows
    }

    /// Bounds of the visible part of a row, for hit testing and the accessibility tree.
    pub fn visible_row_rect(&self, index: usize) -> Option<Rect> {
        let list = self.list_rect();
        let row = self.row_rect(index);
        let top = row.y.max(list.y);
        let bottom = row.bottom().min(list.bottom());
        (index < self.paths.len() && bottom > top)
            .then(|| Rect::new(row.x, top, row.w, bottom - top))
    }

    /// The rows that show, whole or in part.
    pub fn visible_rows(&self) -> Range<usize> {
        let end = ((self.scroll + self.list_rect().h) / ROW_H).ceil() as usize;
        (self.scroll / ROW_H).floor() as usize..end.min(self.names.len())
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        if self.close_rect().contains(x, y) {
            return Some(Part::Close);
        }
        let list = self.list_rect();
        if !list.contains(x, y) {
            return None;
        }
        let index = ((y - list.y + self.scroll) / ROW_H) as usize;
        (index < self.paths.len()).then_some(Part::File(index))
    }

    pub fn max_scroll(&self) -> f32 {
        (self.paths.len() as f32 * ROW_H - self.list_rect().h).max(0.0)
    }

    pub fn scroll_by(&mut self, amount: f32) {
        self.scroll = clamp_scroll(self.scroll, amount, self.max_scroll());
    }

    fn reveal_selection(&mut self) {
        let top = self.selection as f32 * ROW_H;
        let first = (top + ROW_H - self.list_rect().h).min(top);
        self.scroll = self.scroll.clamp(first, top).min(self.max_scroll());
    }

    /// Puts the keyboard focus on a part and shows the ring. False when the row is gone.
    pub fn focus_part(&mut self, part: Part) -> bool {
        if let Part::File(index) = part {
            if index >= self.paths.len() {
                return false;
            }
            self.selection = index;
            self.reveal_selection();
        }
        self.focus = part;
        self.focus_visible = true;
        true
    }

    /// A click on `part`: the focus follows it (without the ring) and the app is told what to do.
    pub fn click(&mut self, part: Part) -> Outcome {
        self.focus_part(part);
        self.focus_visible = false;
        self.outcome(part)
    }

    fn outcome(&self, part: Part) -> Outcome {
        match part {
            Part::Close => Outcome::Close,
            // The playing row stays as it is.
            Part::File(index) if index == self.current => Outcome::None,
            Part::File(index) => Outcome::Play(index),
        }
    }

    /// A key. Moving the selection plays nothing; Enter and Space on a row do.
    pub fn key(&mut self, key: PanelKey) -> Outcome {
        let last = self.paths.len().saturating_sub(1);
        let page = (self.list_rect().h / ROW_H).floor().max(1.0) as isize;
        let index = match key {
            PanelKey::Tab { backwards } => {
                // Two stops, in reading order: the Close button, then the list.
                let stop = isize::from(self.focus != Part::Close);
                let next = (stop + if backwards { -1 } else { 1 }).rem_euclid(2);
                let part = if next == 1 && !self.paths.is_empty() {
                    Part::File(self.selection)
                } else {
                    Part::Close
                };
                self.focus_part(part);
                return Outcome::None;
            }
            PanelKey::Activate => {
                self.focus_part(self.focus);
                return self.outcome(self.focus);
            }
            PanelKey::Line(step) => self.selection.saturating_add_signed(step),
            PanelKey::Page(step) => self.selection.saturating_add_signed(step * page),
            PanelKey::Home => 0,
            PanelKey::End => last,
        };
        self.focus_part(Part::File(index.min(last)));
        Outcome::None
    }
}

#[cfg(test)]
mod tests;
