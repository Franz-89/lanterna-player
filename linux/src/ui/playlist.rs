//! The playlist side panel (Ctrl+P): the files of the open file's playlist in playing order, the
//! current one marked, with a close button. Port of windows/src/ui/playlist_panel.rs: same rows,
//! same keyboard model (Up/Down, Page, Home/End, Tab between the close button and the list). Pure
//! apart from `draw`, so the geometry and the keys are unit tested.

use std::path::{Path, PathBuf};

use super::layout::Rect;
use super::model::Icon;
use super::paint::{Align, Font, Painter};
use crate::strings;
use crate::theme;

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
    scroll: f32,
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
                p.file_name()
                    .unwrap_or(p.as_os_str())
                    .to_string_lossy()
                    .into_owned()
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
        theme::SETTINGS_W.min((client_w - 2.0 * theme::SETTINGS_INSET).max(0.0))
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
        Rect::new(
            (self.width - theme::SETTINGS_PAD - 36.0).max(0.0),
            18.0,
            36.0,
            36.0,
        )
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

    /// Bounds of the visible part of a row, for hit testing and the accessibility tree.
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
        self.scroll = (self.scroll + amount).clamp(0.0, self.max_scroll());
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

    pub fn draw(&self, p: &Painter) {
        let pad = theme::SETTINGS_PAD;
        p.text(
            strings::text(strings::Key::PlaylistTitle),
            Rect::new(pad, 18.0, (self.width - 2.0 * pad - 44.0).max(0.0), 36.0),
            Align::Left,
            Font::TITLE,
            theme::TEXT,
        );
        let close = self.close_rect();
        let close_bg = match (self.pressed, self.hot) {
            (Some(Part::Close), _) => theme::PRESSED_BG,
            (_, Some(Part::Close)) => theme::HOVER_BG,
            _ => theme::BUTTON_BG,
        };
        p.fill_rrect(close, close.h / 2.0, close_bg);
        p.stroke_rrect(close, close.h / 2.0, p.hairline, theme::BUTTON_BORDER);
        let (cx, cy) = close.center();
        p.icon(Icon::Close, cx, cy, theme::CHEVRON_SIZE, theme::ICON);
        if self.focus_visible && self.focus == Part::Close {
            p.focus(close, close.h / 2.0);
        }
        let list = self.list_rect();
        p.fill_rrect(
            Rect::new(list.x, list.y - 10.0, list.w, p.hairline),
            0.0,
            theme::BUTTON_BORDER,
        );
        let first = (self.scroll / ROW_H).floor() as usize;
        let end = (((self.scroll + list.h) / ROW_H).ceil() as usize).min(self.names.len());
        p.push_clip(list);
        for i in first..end {
            let r = self.row_rect(i).inflate(-1.0, -2.0);
            let part = Part::File(i);
            let current = i == self.current;
            if current {
                p.fill_rrect(r, 7.0, theme::WARM.with_alpha(0.16));
                p.fill_rrect(
                    Rect::new(r.x + 3.0, r.y + 6.0, 2.0, r.h - 12.0),
                    1.0,
                    theme::WARM,
                );
            }
            if self.pressed == Some(part) || self.hot == Some(part) {
                let bg = if self.pressed == Some(part) {
                    theme::PRESSED_BG
                } else {
                    theme::HOVER_BG
                };
                p.fill_rrect(r, 7.0, bg);
            }
            p.text(
                &self.names[i],
                Rect::new(r.x + 12.0, r.y, (r.w - 24.0).max(0.0), r.h),
                Align::Left,
                Font::BODY,
                if current { theme::WARM } else { theme::TEXT },
            );
            if self.focus_visible && self.focus == part {
                p.focus(r, 7.0);
            }
        }
        p.pop();
        let max = self.max_scroll();
        if max > 0.0 && list.h > 0.0 {
            let h = (list.h * list.h / (list.h + max)).clamp(12.0_f32.min(list.h), list.h);
            let y = list.y + (list.h - h) * self.scroll / max;
            p.fill_rrect(
                Rect::new(self.width - 10.0, y, 3.0, h),
                1.5,
                theme::SLIDER_BUFFERED,
            );
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn paths(len: usize) -> Vec<PathBuf> {
        (0..len)
            .map(|i| PathBuf::from(format!("folder/file {i}.mp4")))
            .collect()
    }

    #[test]
    fn the_panel_is_never_wider_than_the_window_less_its_insets() {
        assert_eq!(PlaylistPanel::width_for(1280.0), theme::SETTINGS_W);
        assert_eq!(
            PlaylistPanel::width_for(theme::AUDIO_MIN_W as f32),
            theme::AUDIO_MIN_W as f32 - 2.0 * theme::SETTINGS_INSET
        );
        assert_eq!(PlaylistPanel::width_for(10.0), 0.0);
        let mut p = PlaylistPanel::new(theme::SETTINGS_W, 400.0, paths(3), 0);
        p.set_size(336.0, 400.0);
        assert!(p.close_rect().right() <= 336.0);
        assert!(p.list_rect().right() <= 336.0);
    }

    #[test]
    fn clips_rows_to_the_list_and_hits_the_visible_part() {
        let mut p = PlaylistPanel::new(
            theme::SETTINGS_W,
            theme::SETTINGS_HEADER_H + 12.0 + ROW_H * 2.5,
            paths(8),
            0,
        );
        assert!(p.close_rect().right() <= theme::SETTINGS_W);
        assert_eq!(p.names()[0], "file 0.mp4");
        let list = p.list_rect();
        let x = list.center().0;
        assert_eq!(p.hit(x, list.y - 1.0), None);
        assert_eq!(p.hit(x, list.y), Some(Part::File(0)));
        assert_eq!(p.visible_row_rect(2).unwrap().h, ROW_H / 2.0);
        assert_eq!(p.hit(x, list.bottom()), None);
        p.scroll_by(ROW_H);
        assert_eq!(p.hit(x, list.y), Some(Part::File(1)));
        assert_eq!(p.visible_row_rect(0), None);
        let (x, y) = p.close_rect().center();
        assert_eq!(p.hit(x, y), Some(Part::Close));
    }

    #[test]
    fn keyboard_scrolls_and_selects_without_changing_the_current_file() {
        let mut p = PlaylistPanel::new(
            360.0,
            theme::SETTINGS_HEADER_H + 12.0 + ROW_H * 3.0,
            paths(12),
            1,
        );
        assert!(!p.focus_visible);
        p.key(PanelKey::Page(1));
        assert_eq!(p.focus, Part::File(4));
        assert_eq!(p.visible_row_rect(4).unwrap().h, ROW_H);
        // Enter plays the row the keyboard is on; the playing row stays as it is.
        assert_eq!(p.key(PanelKey::Activate), Outcome::Play(4));
        assert_eq!(p.current, 1);
        assert!(p.focus_visible);
        p.key(PanelKey::End);
        p.key(PanelKey::Line(-1));
        assert_eq!(p.focus, Part::File(10));
        p.key(PanelKey::Page(-1));
        assert_eq!(p.focus, Part::File(7));
        p.key(PanelKey::Home);
        assert_eq!((p.focus, p.scroll), (Part::File(0), 0.0));
        p.key(PanelKey::Tab { backwards: false });
        assert_eq!(p.key(PanelKey::Activate), Outcome::Close);
        p.key(PanelKey::Tab { backwards: true });
        assert_eq!(p.focus, Part::File(0));
        p.key(PanelKey::Tab { backwards: true });
        assert_eq!(p.focus, Part::Close);
        p.key(PanelKey::Tab { backwards: false });
        assert_eq!(p.focus, Part::File(0));
    }

    #[test]
    fn clicking_the_playing_row_does_nothing_and_another_plays_it() {
        let mut p = PlaylistPanel::new(360.0, 400.0, paths(5), 2);
        assert_eq!(p.click(Part::File(2)), Outcome::None);
        assert_eq!(p.click(Part::File(4)), Outcome::Play(4));
        assert!(!p.focus_visible, "a click does not show the ring");
        assert_eq!(p.click(Part::Close), Outcome::Close);
    }

    #[test]
    fn changing_the_playlist_reveals_its_current_row_and_invalidates_pressed_items() {
        let mut p = PlaylistPanel::new(360.0, 180.0, paths(4), 0);
        p.pressed = Some(Part::File(0));
        assert!(p.replace(paths(12), 10));
        assert_eq!(p.current, 10);
        assert_eq!(p.focus, Part::File(10));
        assert_eq!(p.visible_row_rect(10).unwrap().h, ROW_H);
        assert_eq!(p.pressed, None);
        assert!(!p.replace(paths(12), 10));
    }

    #[test]
    fn an_empty_list_keeps_the_close_button_as_the_only_stop() {
        let mut p = PlaylistPanel::new(360.0, 300.0, Vec::new(), 0);
        p.key(PanelKey::Tab { backwards: false });
        assert_eq!(p.focus, Part::Close);
        p.key(PanelKey::End);
        assert_eq!(p.hit(40.0, 100.0), None);
    }
}
