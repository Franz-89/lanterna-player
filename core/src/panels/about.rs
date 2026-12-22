//! The "About" panel: version, credits and the third-party licences.

use super::{
    PanelKey, Scroll, WHEEL_STEP, clamp_scroll, close_rect, inner_width, scroll_key_offset,
};
use super::{in_viewport, shows, step_stop, viewport_height};
use crate::common::components::Component;
use crate::controls::Rect;
use crate::controls::sizes::{SETTINGS_HEADER_H, SETTINGS_PAD, SETTINGS_W};
use crate::input::Texts;

/// A clickable part of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Close,
    Licences,
    Notices,
}

/// What the panel asks the application to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    None,
    Close,
    OpenLicences,
    OpenNotices,
}

const ITEM_H: f32 = 44.0;
const BUTTON_H: f32 = 40.0;
const BUTTON_GAP: f32 = 8.0;
/// The scale of the lantern of the empty window at the top of the panel.
pub const LANTERN_SCALE: f32 = 0.62;

pub struct AboutPanel {
    pub version: String,
    pub components: Vec<Component>,
    /// The licences folder exists: the "open" button is offered.
    pub has_licences: bool,
    /// The third-party notices exist: their button is offered.
    pub has_notices: bool,
    pub scroll: f32,
    pub height: f32,
    pub hot: Option<Part>,
    pub pressed: Option<Part>,
    pub focus: Part,
    pub focus_visible: bool,
}

/// Positions of everything below the header, unscrolled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub licences: Option<Rect>,
    pub notices: Option<Rect>,
    pub separator_y: f32,
    pub heading_y: f32,
    pub list_y: f32,
}

impl AboutPanel {
    pub fn new(
        version: &str,
        components: Vec<Component>,
        has_licences: bool,
        has_notices: bool,
        height: f32,
    ) -> AboutPanel {
        let mut p = AboutPanel {
            version: version.to_owned(),
            components,
            has_licences,
            has_notices,
            scroll: 0.0,
            height,
            hot: None,
            pressed: None,
            focus: Part::Close,
            focus_visible: false,
        };
        p.focus = p.stops().get(1).copied().unwrap_or(Part::Close);
        p
    }

    pub fn close_rect() -> Rect {
        close_rect(SETTINGS_W)
    }

    pub fn layout(&self) -> Layout {
        let mut y = 250.0;
        let mut button = |present: bool| {
            present.then(|| {
                let r = Rect::new(SETTINGS_PAD, y, inner_width(), BUTTON_H);
                y += BUTTON_H + BUTTON_GAP;
                r
            })
        };
        let licences = button(self.has_licences);
        let notices = button(self.has_notices);
        let separator_y = y + 6.0;
        Layout {
            licences,
            notices,
            separator_y,
            heading_y: separator_y + 14.0,
            list_y: separator_y + 14.0 + 30.0,
        }
    }

    /// The text lines of the list: one per component, or the fallback when there are none.
    pub fn item_texts(&self, text: Texts) -> Vec<String> {
        if self.components.is_empty() {
            vec![text("about_no_licenses").to_string()]
        } else {
            self.components.iter().map(|c| c.spoken(text)).collect()
        }
    }

    pub fn item_count(&self) -> usize {
        self.components.len().max(1)
    }

    fn item_h(&self) -> f32 {
        if self.components.is_empty() {
            30.0
        } else {
            ITEM_H
        }
    }

    pub fn content_height(&self) -> f32 {
        self.layout().list_y + self.item_count() as f32 * self.item_h() + 16.0
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height() - self.height).max(0.0)
    }

    pub fn set_height(&mut self, height: f32) {
        self.height = height;
        self.scroll_by(0.0);
    }

    pub fn scroll_by(&mut self, delta: f32) {
        self.scroll = clamp_scroll(self.scroll, delta, self.max_scroll());
    }

    pub fn scroll_key(&mut self, key: Scroll) {
        let view = viewport_height(self.height);
        self.scroll = scroll_key_offset(self.scroll, key, view, self.max_scroll(), WHEEL_STEP);
    }

    /// Rectangle of a part, scrolled (the close button is fixed).
    pub fn part_rect(&self, part: Part) -> Option<Rect> {
        let l = self.layout();
        let shift = |r: Option<Rect>| {
            r.map(|r| Rect {
                y: r.y - self.scroll,
                ..r
            })
        };
        match part {
            Part::Close => Some(Self::close_rect()),
            Part::Licences => shift(l.licences),
            Part::Notices => shift(l.notices),
        }
    }

    /// Rectangle of the version line (scrolled).
    pub fn version_rect(&self) -> Rect {
        Rect::new(SETTINGS_PAD, 186.0 - self.scroll, inner_width(), 22.0)
    }

    /// Rectangle of list entry `i` (scrolled).
    pub fn item_rect(&self, i: usize) -> Rect {
        let y = self.layout().list_y + i as f32 * self.item_h() - self.scroll;
        Rect::new(SETTINGS_PAD, y, inner_width(), self.item_h())
    }

    /// True when a scrolled rectangle shows at least partly under the header.
    pub fn is_visible(&self, r: Rect) -> bool {
        shows(r, self.height)
    }

    pub fn parts(&self) -> Vec<(Part, Rect)> {
        [Part::Close, Part::Licences, Part::Notices]
            .into_iter()
            .filter_map(|p| self.part_rect(p).map(|r| (p, r)))
            .collect()
    }

    /// The part under a point; controls scrolled under the header are not clickable there.
    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        let in_rows = in_viewport(y, self.height);
        self.parts()
            .into_iter()
            .find(|(p, r)| r.contains(x, y) && (*p == Part::Close || in_rows))
            .map(|(p, _)| p)
    }

    pub fn stops(&self) -> Vec<Part> {
        self.parts().into_iter().map(|(p, _)| p).collect()
    }

    fn move_focus(&mut self, delta: i32) {
        if let Some(stop) = step_stop(&self.stops(), self.focus, delta) {
            self.focus = stop;
        }
        self.focus_visible = true;
        self.scroll_to_focus();
    }

    fn scroll_to_focus(&mut self) {
        let Some(r) = self
            .part_rect(self.focus)
            .filter(|_| self.focus != Part::Close)
        else {
            return;
        };
        let (top, h) = (r.y + self.scroll, r.h);
        if top - self.scroll < SETTINGS_HEADER_H {
            self.scroll = top - SETTINGS_HEADER_H - 10.0;
        } else if top + h - self.scroll > self.height - 8.0 {
            self.scroll = top + h - self.height + 8.0;
        }
        self.scroll_by(0.0);
    }

    fn activate(part: Part) -> Outcome {
        match part {
            Part::Close => Outcome::Close,
            Part::Licences => Outcome::OpenLicences,
            Part::Notices => Outcome::OpenNotices,
        }
    }

    /// Activates a part with the pointer.
    pub fn click(&mut self, part: Part) -> Outcome {
        self.focus_visible = false;
        self.focus = part;
        Self::activate(part)
    }

    /// Handles a focus or activation key (the arrows scroll the list).
    pub fn key(&mut self, key: PanelKey) -> Outcome {
        match key {
            PanelKey::Tab { backwards } => self.move_focus(if backwards { -1 } else { 1 }),
            PanelKey::Left => self.move_focus(-1),
            PanelKey::Right => self.move_focus(1),
            PanelKey::Up => self.scroll_key(Scroll::Line(-1)),
            PanelKey::Down => self.scroll_key(Scroll::Line(1)),
            PanelKey::Activate => {
                self.focus_visible = true;
                return Self::activate(self.focus);
            }
        }
        Outcome::None
    }
}

#[cfg(test)]
mod tests;
