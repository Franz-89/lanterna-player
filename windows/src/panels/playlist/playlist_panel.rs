//! The playlist overlay: row geometry, keyboard selection and drawing.

use std::path::{Path, PathBuf};

use crate::draw::gfx::{Canvas, Result};
use crate::panels::overlay_draw::{OverlayHeader, close_rect, draw_header, draw_scrollbar};
use crate::panels::scroll::clamp_scroll;
use crate::platform::util::Rect;
use crate::strings::{self, Key};
use crate::theme;

const ROW_H: f32 = 34.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Close,
    File(usize),
}

#[derive(Debug, Clone, Copy)]
pub enum PanelKey {
    Line(isize),
    Page(isize),
    Home,
    End,
    Tab { backwards: bool },
    Activate,
}

pub struct PlaylistPanel {
    pub width: f32,
    pub height: f32,
    paths: Vec<PathBuf>,
    names: Vec<String>,
    pub current: usize,
    selection: usize,
    pub focus: Part,
    pub focus_visible: bool,
    pub hot: Option<Part>,
    pub pressed: Option<Part>,
    scroll: f32,
}

impl PlaylistPanel {
    pub fn width_for(client: f32) -> f32 {
        theme::SETTINGS_W.min((client - 2.0 * theme::SETTINGS_INSET).max(0.0))
    }

    pub fn new(width: f32, height: f32, paths: Vec<PathBuf>, current: usize) -> Self {
        let mut panel = Self {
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

    pub fn replace(&mut self, paths: Vec<PathBuf>, current: usize) -> bool {
        let current = current.min(paths.len().saturating_sub(1));
        if self.paths == paths && self.current == current {
            return false;
        }
        self.names = paths
            .iter()
            .map(|p| {
                lanterna_core::library::series::playlist_label(p)
                    .unwrap_or_else(|| lanterna_core::media::address::display_name(p))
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
        // A click that began in the previous order must not activate a different item on release.
        self.pressed = self.pressed.filter(|p| *p == Part::Close);
        self.reveal_selection();
        true
    }

    pub fn set_size(&mut self, width: f32, height: f32) {
        if (width, height) != (self.width, self.height) {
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
        close_rect(self.width, true)
    }

    pub fn list_rect(&self) -> Rect {
        let pad = theme::SETTINGS_PAD;
        let top = theme::SETTINGS_HEADER_H;
        Rect::new(
            pad,
            top,
            (self.width - 2.0 * pad).max(0.0),
            (self.height - top - 12.0).max(0.0),
        )
    }

    fn row_rect(&self, index: usize) -> Rect {
        let list = self.list_rect();
        Rect::new(
            list.x,
            list.y + index as f32 * ROW_H - self.scroll,
            list.w,
            ROW_H,
        )
    }

    /// Bounds of the visible part of a row, for hit testing and UI Automation.
    pub fn visible_row_rect(&self, index: usize) -> Option<Rect> {
        let list = self.list_rect();
        let row = self.row_rect(index);
        let top = row.y.max(list.y);
        let bottom = row.bottom().min(list.bottom());
        (index < self.paths.len() && bottom > top)
            .then(|| Rect::new(row.x, top, row.w, bottom - top))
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

    fn max_scroll(&self) -> f32 {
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

    pub fn key(&mut self, key: PanelKey) -> Option<Part> {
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
                return None;
            }
            PanelKey::Activate => {
                self.focus_part(self.focus);
                return Some(self.focus);
            }
            PanelKey::Line(step) => self.selection.saturating_add_signed(step),
            PanelKey::Page(step) => self.selection.saturating_add_signed(step * page),
            PanelKey::Home => 0,
            PanelKey::End => last,
        };
        self.focus_part(Part::File(index.min(last)));
        None
    }

    pub fn draw(&self, c: &Canvas) -> Result<()> {
        let pad = theme::SETTINGS_PAD;
        draw_header(
            c,
            OverlayHeader {
                title: strings::text(Key::PlaylistTitle),
                title_w: (self.width - 2.0 * pad - 44.0).max(0.0),
                panel_w: self.width,
                clamp_close: true,
                close_fill: lanterna_kit::controls::interaction_highlight(
                    self.hot == Some(Part::Close),
                    self.pressed == Some(Part::Close),
                ),
                close_focused: self.focus_visible && self.focus == Part::Close,
            },
        );
        let list = self.list_rect();
        let first = (self.scroll / ROW_H).floor() as usize;
        let end = (((self.scroll + list.h) / ROW_H).ceil() as usize).min(self.names.len());
        c.push_clip(list);
        for i in first..end {
            let r = self.row_rect(i).inflate(-1.0, -2.0);
            let part = Part::File(i);
            let current = i == self.current;
            if current {
                c.fill_rrect(r, 7.0, theme::WARM.with_alpha(0.16));
                c.fill_rrect(
                    Rect::new(r.x + 3.0, r.y + 6.0, 2.0, r.h - 12.0),
                    1.0,
                    theme::WARM,
                );
            }
            if let Some(bg) = lanterna_kit::controls::interaction_highlight(
                self.hot == Some(part),
                self.pressed == Some(part),
            ) {
                c.fill_rrect(r, 7.0, bg);
            }
            let text = Rect::new(r.x + 12.0, r.y, (r.w - 24.0).max(0.0), r.h);
            c.text(
                &self.names[i],
                text,
                &c.fonts.body,
                if current { theme::WARM } else { theme::TEXT },
            );
            if self.focus_visible && self.focus == part {
                c.focus(r, 7.0);
            }
        }
        c.pop_clip();
        let max = self.max_scroll();
        if max > 0.0 && list.h > 0.0 {
            draw_scrollbar(c, list.y, list.h, self.width - 10.0, self.scroll, max, 12.0);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
